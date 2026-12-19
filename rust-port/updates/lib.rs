//! Windows x64, portable single-file builds. Call check on a worker thread.
use serde_json::Value;
#[cfg(test)]
mod tests;
use sha2::{Digest, Sha256};
use std::{
    io::{self, Read, Seek, SeekFrom, Write},
    path::Path,
    time::Duration,
};

const API: &str = "https://api.github.com/repos/versh72/yarust-browser/releases/latest";
const DOWNLOAD: &str = "https://github.com/versh72/yarust-browser/releases/download";
const NAME: &str = "yarust-browser.exe";
const LIMIT: u64 = 512 * 1024 * 1024;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[derive(Debug)]
pub struct Offer {
    version: String,
    url: String,
    size: u64,
    digest: String,
}

fn numeric(s: &str) -> Result<[u32; 3]> {
    let mut parts = s.split('.');
    let mut v = [0; 3];
    for n in &mut v {
        let p = parts.next().ok_or("short version")?;
        *n = p.parse()?;
        if n.to_string() != p {
            return Err("non-canonical version".into());
        }
    }
    if parts.next().is_some() {
        return Err("long version".into());
    }
    Ok(v)
}

fn parse(current: &str, data: &[u8]) -> Result<Option<Offer>> {
    let r: Value = serde_json::from_slice(data)?;
    if r["draft"] != false || r["prerelease"] != false {
        return Ok(None);
    }
    let tag = r["tag_name"].as_str().ok_or("missing tag")?;
    let v = tag.strip_prefix('v').ok_or("unexpected tag")?;
    if numeric(v)? <= numeric(current)? {
        return Ok(None);
    }
    let mut assets = r["assets"]
        .as_array()
        .ok_or("missing assets")?
        .iter()
        .filter(|a| a["name"] == NAME);
    let a = assets.next().ok_or("missing executable")?;
    let url = format!("{DOWNLOAD}/{tag}/{NAME}");
    let size = a["size"].as_u64().ok_or("missing size")?;
    let digest = a["digest"]
        .as_str()
        .and_then(|d| d.strip_prefix("sha256:"))
        .ok_or("missing digest")?;
    if assets.next().is_some()
        || a["state"] != "uploaded"
        || a["browser_download_url"] != url
        || !(256..=LIMIT).contains(&size)
        || digest.len() != 64
        || !digest.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err("invalid release asset".into());
    }
    Ok(Some(Offer {
        version: v.into(),
        url,
        size,
        digest: digest.to_ascii_lowercase(),
    }))
}

fn client(seconds: u64) -> ureq::Agent {
    ureq::Agent::config_builder()
        .https_only(true)
        .max_redirects(4)
        .timeout_global(Some(Duration::from_secs(seconds)))
        .user_agent("yarust-browser/updater")
        .build()
        .into()
}
/// Pass the version of the running application, not the updater crate.
pub fn check(current: &str) -> Result<Option<Offer>> {
    numeric(current)?;
    let mut response = match client(15)
        .get(API)
        .header("Accept", "application/vnd.github+json")
        .call()
    {
        Err(ureq::Error::StatusCode(404)) => return Ok(None),
        other => other?,
    };
    if response.status() != 200 {
        return Err("unexpected release response".into());
    }
    let body = response
        .body_mut()
        .with_config()
        .limit(2 * 1024 * 1024)
        .read_to_vec()?;
    parse(current, &body)
}

impl Offer {
    pub fn version(&self) -> &str {
        &self.version
    }
    fn stage(&self, dir: &Path, reader: impl Read) -> Result<tempfile::NamedTempFile> {
        let mut temp = tempfile::Builder::new()
            .prefix(".yarust-")
            .tempfile_in(dir)?;
        let mut hash = Sha256::new();
        let mut buf = [0; 32768];
        let mut input = reader.take(self.size + 1);
        let mut total = 0;
        loop {
            let n = input.read(&mut buf)?;
            if n == 0 {
                break;
            }
            total += n as u64;
            hash.update(&buf[..n]);
            temp.write_all(&buf[..n])?;
        }
        if total != self.size || format!("{:x}", hash.finalize()) != self.digest {
            return Err("size or SHA-256 mismatch".into());
        }
        let mut header = [0; 64];
        temp.rewind()?;
        temp.read_exact(&mut header)?;
        if &header[..2] != b"MZ" {
            return Err("not an executable".into());
        }
        temp.seek(SeekFrom::Start(
            u32::from_le_bytes(header[60..64].try_into()?) as u64,
        ))?;
        temp.read_exact(&mut header)?;
        if &header[..6] != b"PE\0\0\x64\x86"
            || header[22] & 2 == 0
            || header[23] & 0x20 != 0
            || &header[24..26] != b"\x0b\x02"
        {
            return Err("expected x64 PE32+ application".into());
        }
        temp.as_file().sync_all()?;
        Ok(temp)
    }
    /// The host must save its session before calling and exit normally on true.
    /// Never use the vendor's browser.exe or a path supplied by a website.
    #[cfg(all(windows, target_arch = "x86_64"))]
    pub fn prompt_and_install(self) -> Result<bool> {
        #[link(name = "user32")]
        extern "system" {
            fn MessageBoxW(owner: isize, text: *const u16, title: *const u16, flags: u32) -> i32;
        }
        let exe = std::env::current_exe()?.canonicalize()?;
        if exe.file_name() != Some(NAME.as_ref()) {
            return Err("wrong application".into());
        }
        let title: Vec<u16> = "YaRust — обновление\0".encode_utf16().collect();
        let text:Vec<u16>=format!("Доступна версия {} из versh72/yarust-browser на GitHub.\nСкачать и установить сейчас? Новая версия заработает при следующем запуске.\0",self.version).encode_utf16().collect();
        // MB_YESNO | MB_ICONINFORMATION | MB_DEFBUTTON2; only IDYES installs.
        if unsafe { MessageBoxW(0, text.as_ptr(), title.as_ptr(), 0x124) } != 6 {
            return Ok(false);
        }
        let mut response = client(300).get(&self.url).call()?;
        if response.status() != 200 {
            return Err("unexpected download response".into());
        }
        let staged = self.stage(
            exe.parent().ok_or("missing directory")?,
            response.body_mut().as_reader(),
        )?;
        replace(&exe, staged)?;
        Ok(true)
    }
}

fn replace(exe: &Path, temp: tempfile::NamedTempFile) -> io::Result<()> {
    let backup = exe.with_extension("exe.previous");
    std::fs::rename(exe, &backup)?;
    if let Err(failure) = temp.persist_noclobber(exe) {
        if !exe.try_exists()? {
            std::fs::rename(&backup, exe)?;
        }
        return Err(failure.error);
    }
    Ok(())
}

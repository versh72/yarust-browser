//! Rust | browser.exe | Windows x64 | Yandex 26.11.2.1267 resource packs
use std::fs::File;
use std::io::{self, Read, Take, Write};
use std::path::Path;

include!("webui_paths.rs");
include!("devtools_paths.rs");
include!("internal_paths.rs");

pub struct Pack {
    file: File,
    encoding: u8,
    index: Vec<u8>,
    count: usize,
    aliases: usize,
    resources_26_11_3_960: bool,
}

#[derive(Clone, Copy)]
pub enum ImageScale {
    Percent100,
    Percent200,
}

pub struct ImagePack(Pack);

#[derive(Clone, Copy)]
pub enum GrammaticalGender {
    Feminine,
    Masculine,
    Neuter,
}

pub struct LocalizedResources {
    locale_directory: std::path::PathBuf,
    name: &'static str,
    base: Pack,
    variant: Option<Pack>,
}

impl LocalizedResources {
    pub fn open(directory: &Path, locale: &str, gender: Option<GrammaticalGender>) -> io::Result<Self> {
        let name = Pack::locale_name(locale)?;
        let base = Pack::open_locale(directory, name)?;
        let mut resources = Self { locale_directory: directory.join("Locales"), name, base, variant: None };
        resources.set_gender(gender)?;
        Ok(resources)
    }

    /// Keep the validated base index and commit the override only after opening it succeeds.
    pub fn set_gender(&mut self, gender: Option<GrammaticalGender>) -> io::Result<()> {
        self.variant = match gender {
            Some(gender) => {
                let suffix = match gender {
                    GrammaticalGender::Feminine => "FEMININE",
                    GrammaticalGender::Masculine => "MASCULINE",
                    GrammaticalGender::Neuter => "NEUTER",
                };
                let pack = Pack::open(self.locale_directory.join(format!("{}_{suffix}.pak", self.name)))?;
                if pack.encoding == 0 {
                    return Err(invalid());
                }
                (pack.count != 0).then_some(pack)
            }
            None => None,
        };
        Ok(())
    }

    pub fn read_string(&self, id: u16, output: &mut String) -> io::Result<bool> {
        if let Some(pack) = &self.variant {
            if pack.read_localized_string(id, output)? {
                return Ok(true);
            }
        }
        self.base.read_localized_string(id, output)
    }
}

impl ImagePack {
    pub fn open(directory: &Path, scale: ImageScale) -> io::Result<Self> {
        let filename = match scale {
            ImageScale::Percent100 => "browser_100_percent.pak",
            ImageScale::Percent200 => "browser_200_percent.pak",
        };
        Ok(Self(Pack::open(directory.join(filename))?))
    }

    pub fn copy_image(&self, id: u16, output: &mut impl Write) -> io::Result<Option<u64>> {
        self.0.copy_decoded(id, output)
    }
}

pub struct ResourceReader<'a> {
    file: &'a File,
    position: u64,
}

impl Read for ResourceReader<'_> {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        #[cfg(windows)]
        let count = std::os::windows::fs::FileExt::seek_read(self.file, output, self.position)?;
        #[cfg(unix)]
        let count = std::os::unix::fs::FileExt::read_at(self.file, output, self.position)?;
        self.position += count as u64;
        Ok(count)
    }
}

fn word(bytes: &[u8]) -> u16 {
    u16::from_le_bytes([bytes[0], bytes[1]])
}

fn offset(bytes: &[u8]) -> u32 {
    u32::from_le_bytes([bytes[2], bytes[3], bytes[4], bytes[5]])
}

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "invalid version 5 resource pack",
    )
}

impl Pack {
    fn locale_name(locale: &str) -> io::Result<&'static str> {
        const INSTALLED: [&str; 16] = [
            "cs", "de", "en-US", "es", "fr", "it", "ja", "kk", "pt-BR", "pt-PT",
            "ru", "tr", "uk", "uz", "zh-CN", "zh-TW",
        ];
        INSTALLED.iter().copied().find(|tag| tag.eq_ignore_ascii_case(locale))
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "unsupported locale"))
    }

    /// Opens only the requested translation's index. String payloads stay on disk.
    pub fn open_locale(version_directory: &Path, locale: &str) -> io::Result<Self> {
        let name = Self::locale_name(locale)?;
        let pack = Self::open(version_directory.join("Locales").join(format!("{name}.pak")))?;
        if pack.encoding == 0 {
            return Err(invalid());
        }
        Ok(pack)
    }

    pub fn open(path: impl AsRef<Path>) -> io::Result<Self> {
        let path = path.as_ref();
        let mut file = File::open(path)?;
        let size = file.metadata()?.len();
        let mut header = [0; 12];
        file.read_exact(&mut header)?;
        if header[..4] != 5u32.to_le_bytes() || header[4] > 2 {
            return Err(invalid());
        }
        let count = usize::from(word(&header[8..]));
        let aliases = usize::from(word(&header[10..]));
        let index_len = (count + 1) * 6 + aliases * 4;
        if size < (12 + index_len) as u64 {
            return Err(invalid());
        }
        let mut index = vec![0; index_len];
        file.read_exact(&mut index)?;
        let pack = Self {
            file,
            encoding: header[4],
            index,
            count,
            aliases,
            resources_26_11_3_960: path.ends_with("26.11.3.960/resources.pak"),
        };
        let end = pack.entry(count);
        if word(end) != 0
            || u64::from(offset(end)) != size
            || offset(pack.entry(0)) < (12 + index_len) as u32
        {
            return Err(invalid());
        }
        for i in 0..count {
            if offset(pack.entry(i)) > offset(pack.entry(i + 1))
                || (i > 0 && word(pack.entry(i - 1)) >= word(pack.entry(i)))
            {
                return Err(invalid());
            }
        }
        // Both ID tables are sorted. Check for collisions in a single pass
        // without building a third table when the browser opens a locale.
        let mut direct = 0;
        for i in 0..aliases {
            let alias = pack.alias(i);
            let id = word(alias);
            while direct < count && word(pack.entry(direct)) < id {
                direct += 1;
            }
            if usize::from(word(&alias[2..])) >= count
                || (i > 0 && word(pack.alias(i - 1)) >= id)
                || (direct < count && word(pack.entry(direct)) == id)
            {
                return Err(invalid());
            }
        }
        Ok(pack)
    }

    fn entry(&self, i: usize) -> &[u8] {
        &self.index[i * 6..][..6]
    }

    fn alias(&self, i: usize) -> &[u8] {
        &self.index[(self.count + 1) * 6 + i * 4..][..4]
    }

    fn direct_index(&self, id: u16) -> Option<usize> {
        search(self.count, id, |i| word(self.entry(i)))
    }

    pub fn localized_string(&self, id: u16) -> io::Result<Option<String>> {
        let mut output = String::new();
        Ok(self.read_localized_string(id, &mut output)?.then_some(output))
    }

    /// Reuses the caller's allocation across lookups. A missing ID clears the output.
    pub fn read_localized_string(&self, id: u16, output: &mut String) -> io::Result<bool> {
        output.clear();
        if self.encoding == 0 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "binary resource pack"));
        }
        let Some(mut resource) = self.resource(id)? else { return Ok(false) };
        let length = resource.limit() as usize;
        match self.encoding {
            1 => {
                output.try_reserve(length).map_err(io::Error::other)?;
                match resource.read_to_string(output) {
                    Ok(n) if n == length => {}
                    result => {
                        output.clear();
                        result?;
                        return Err(io::ErrorKind::UnexpectedEof.into());
                    }
                }
            }
            2 if length % 2 == 0 => {
                if let Err(error) = read_utf16(&mut resource, length, output) {
                    output.clear();
                    return Err(error);
                }
            }
            _ => return Err(invalid()),
        }
        Ok(true)
    }

    pub fn copy_webui_path(&self, path: &str, output: &mut impl Write) -> io::Result<Option<u64>> {
        // Resource descriptor at file offset 0x115c30a0 in 26.11.3.960 browser.dll.
        if self.resources_26_11_3_960 && path == "mojo/mojo/public/js/bindings.js" {
            return self.copy_decoded(784, output);
        }
        self.copy_named(PATHS, path, output)
    }

    pub fn copy_devtools_path(&self, path: &str, output: &mut impl Write) -> io::Result<Option<u64>> {
        self.copy_named(DEVTOOLS_PATHS, path, output)
    }

    pub fn copy_internal_page(&self, host: &str, path: &str, output: &mut impl Write) -> io::Result<Option<u64>> {
        let path = path.strip_prefix('/').unwrap_or(path);
        if host == "resources" {
            return self.copy_webui_path(path, output);
        }
        let (table, default_page) = match host {
            "safe-browsing" => (SAFE_BROWSING, "safe_browsing.html"),
            "user-actions" => (USER_ACTIONS, "user_actions.html"),
            "version" => (VERSION, "about_version.html"),
            "bookmarks" => (BOOKMARKS, "bookmarks.html"),
            "components" => (COMPONENTS, "components.html"),
            "policy" => (POLICY, "policy.html"),
            "flags" => (FLAGS, "flags.html"),
            "chrome-urls" => (CHROME_URLS, "chrome_urls.html"),
            "downloads" => (DOWNLOADS, "downloads.html"),
            "gpu" => (GPU, "gpu_internals.html"),
            "histograms" => (HISTOGRAMS, "histograms_internals.html"),
            "net-export" => (NET_EXPORT, "net_export.html"),
            "translate-internals" => (TRANSLATE_INTERNALS, "translate_internals.html"),
            "history" if self.resources_26_11_3_960 => (HISTORY_26_11_3_960, "history.html"),
            "history" => (HISTORY, "history.html"),
            _ => return Ok(None),
        };
        self.copy_named(table, if path.is_empty() { default_page } else { path }, output)
    }

    fn copy_named(&self, table: &[(&str, u16)], path: &str, output: &mut impl Write) -> io::Result<Option<u64>> {
        let Ok(index) = table.binary_search_by(|&(name, _)| name.cmp(path)) else {
            return Ok(None);
        };
        self.copy_decoded(table[index].1, output)
    }

    pub fn copy_decoded(&self, id: u16, output: &mut impl Write) -> io::Result<Option<u64>> {
        let Some(mut resource) = self.resource(id)? else { return Ok(None) };
        // Most small resources fit in the first positional read. Reuse those
        // bytes for decoding as well as identifying the compression format.
        let expected_raw = resource.limit();
        let mut prefix = [0; 1024];
        let length = expected_raw.min(prefix.len() as u64) as usize;
        resource.read_exact(&mut prefix[..length])?;
        let written = match &prefix[..length] {
            bytes @ [0x1f, 0x8b, ..] => {
                let input = bytes.chain(resource);
                io::copy(&mut flate2::read::MultiGzDecoder::new(input), output)?
            }
            [0x1e, 0x9b, rest @ ..] => {
                let mut input = rest.chain(resource);
                let mut size = [0; 8];
                input.read_exact(&mut size[..6])?;
                let expected = u64::from_le_bytes(size);
                let mut decoder = brotli_decompressor::Decompressor::new(input, 8192);
                let written = io::copy(&mut (&mut decoder).take(expected), output)?;
                if written != expected || decoder.read(&mut [0])? != 0 {
                    return Err(invalid());
                }
                written
            }
            _ => {
                output.write_all(&prefix[..length])?;
                if length as u64 != expected_raw
                    && length as u64 + io::copy(&mut resource, output)? != expected_raw
                {
                    return Err(io::ErrorKind::UnexpectedEof.into());
                }
                expected_raw
            }
        };
        Ok(Some(written))
    }

    pub fn resource(&self, id: u16) -> io::Result<Option<Take<ResourceReader<'_>>>> {
        let index = self.direct_index(id).or_else(|| {
            search(self.aliases, id, |i| word(self.alias(i)))
                .map(|i| usize::from(word(&self.alias(i)[2..])))
        });
        let Some(i) = index else { return Ok(None) };
        let start = offset(self.entry(i));
        let length = offset(self.entry(i + 1)) - start;
        let reader = ResourceReader { file: &self.file, position: u64::from(start) };
        Ok(Some(reader.take(u64::from(length))))
    }
}

fn read_utf16(input: &mut impl Read, mut remaining: usize, output: &mut String) -> io::Result<()> {
    let mut buffer = [0; 1024];
    let mut high = None;
    while remaining > 0 {
        let count = remaining.min(buffer.len());
        input.read_exact(&mut buffer[..count])?;
        remaining -= count;
        // Carry the leading surrogate when a pair straddles the buffer boundary.
        let mut units = high.take().into_iter().chain(buffer[..count].chunks_exact(2).map(word)).peekable();
        while let Some(unit) = units.next() {
            if (0xd800..=0xdbff).contains(&unit) {
                if units.peek().is_none() && remaining > 0 {
                    high = Some(unit);
                    break;
                }
                let low = units.next().filter(|v| (0xdc00..=0xdfff).contains(v)).ok_or_else(invalid)?;
                let scalar = 0x10000 + ((u32::from(unit) - 0xd800) << 10) + u32::from(low) - 0xdc00;
                output.push(char::from_u32(scalar).ok_or_else(invalid)?);
            } else {
                output.push(char::from_u32(u32::from(unit)).ok_or_else(invalid)?);
            }
        }
    }
    Ok(())
}

fn search(count: usize, id: u16, key: impl Fn(usize) -> u16) -> Option<usize> {
    let mut low = 0;
    let mut high = count;
    while low < high {
        let mid = low + (high - low) / 2;
        match key(mid).cmp(&id) {
            std::cmp::Ordering::Less => low = mid + 1,
            std::cmp::Ordering::Greater => high = mid,
            std::cmp::Ordering::Equal => return Some(mid),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    #[test]
    fn utf16_pair_crosses_read_boundary() {
        let expected = "a".repeat(511) + "🙂я";
        let bytes: Vec<_> = expected.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let mut output = String::new();
        super::read_utf16(&mut bytes.as_slice(), bytes.len(), &mut output).unwrap();
        assert_eq!(output, expected);
        assert!(super::read_utf16(&mut &bytes[..1024], 1024, &mut output).is_err());
    }

    use super::*;

    #[test]
    #[ignore = "requires installed Yandex Browser 26.11.2.1267"]
    fn installed_pack_contents() -> io::Result<()> {
        let root = crate::installed_dir();
        let root = root.as_path();
        for (scale, side) in [(ImageScale::Percent100, 16u32), (ImageScale::Percent200, 32)] {
            let images = ImagePack::open(root, scale)?;
            let mut png = Vec::new();
            assert_eq!(images.copy_image(175, &mut png)?, Some(png.len() as u64));
            assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
            assert_eq!(&png[12..16], b"IHDR");
            assert_eq!(&png[16..20], &side.to_be_bytes());
            assert_eq!(&png[20..24], &side.to_be_bytes());
        }
        for locale in ["cs", "de", "EN-us", "es", "fr", "it", "ja", "kk", "pt-BR",
            "pt-PT", "ru", "tr", "uk", "uz", "zh-CN", "zh-TW"] {
            let pack = Pack::open_locale(root, locale)?;
            assert!(!pack.localized_string(105)?.unwrap().is_empty(), "{locale}");
            let mut resources = LocalizedResources::open(root, locale, None)?;
            let base_index = resources.base.index.as_ptr();
            for gender in [GrammaticalGender::Feminine, GrammaticalGender::Masculine, GrammaticalGender::Neuter] {
                resources.set_gender(Some(gender))?;
                assert_eq!(resources.base.index.as_ptr(), base_index);
                assert!(resources.variant.is_none());
                let mut text = String::new();
                assert!(resources.read_string(105, &mut text)?);
                assert_eq!(Some(text), pack.localized_string(105)?);
            }
        }
        let russian = Pack::open_locale(root, "ru")?;
        let mut translation = String::with_capacity(256);
        let capacity = translation.capacity();
        assert!(russian.read_localized_string(105, &mut translation)?);
        assert_eq!(translation, "Настройки Яндекс\u{a0}Браузера");
        assert!(!russian.read_localized_string(u16::MAX, &mut translation)?);
        assert!(translation.is_empty());
        assert_eq!(translation.capacity(), capacity);
        let resources = Pack::open(root.join("resources.pak"))?;
        let updated = root.ends_with("26.11.3.960");
        let mut history = Vec::new();
        resources.copy_internal_page("history", "/", &mut history)?;
        assert!(std::str::from_utf8(&history).unwrap().contains("<history-page>"));
        history.clear();
        resources.copy_internal_page("history", "history.js", &mut history)?;
        assert!(std::str::from_utf8(&history).unwrap().contains("history-page"));
        let mut html = Vec::new();
        crate::version_page::write_version_html(&resources, |key| Some(match key {
            "version" => "26.11.2.1267",
            "command_line" => "тест<&>",
            _ => "",
        }), &mut html)?;
        let html = std::str::from_utf8(&html).unwrap();
        assert!(html.contains("<span>26.11.2.1267</span>"));
        assert!(html.contains("тест&lt;&amp;&gt;"));
        assert!(!html.contains("$i18n"));
        #[cfg(all(windows, target_pointer_width = "64"))]
        {
            let process = crate::version_page::VersionPageProcess::current()?;
            let mut page = Vec::new();
            let locale = LocalizedResources::open(root, "ru", None)?;
            process.write_localized_html(&resources, &locale, |_| Some(""), &mut page)?;
            let page = std::str::from_utf8(&page).unwrap();
            assert!(page.contains(">Командная строка</td>"));
            assert!(page.contains(">Путь к\u{a0}профилю</td>"));
            assert!(page.contains("<span>15.4.80.20</span>"));
            assert!(page.contains("<span>26.11.2.1267</span>"));
            let executable = std::env::current_exe()?;
            let name = executable.file_name().unwrap().to_str().unwrap();
            assert!(page.matches(name).count() >= 2);
        }
        for (host, paths) in [("version", VERSION), ("user-actions", USER_ACTIONS), ("safe-browsing", SAFE_BROWSING), ("flags", FLAGS), ("components", COMPONENTS), ("policy", POLICY), ("chrome-urls", CHROME_URLS), ("bookmarks", BOOKMARKS), ("downloads", DOWNLOADS), ("gpu", GPU), ("histograms", HISTOGRAMS), ("net-export", NET_EXPORT), ("translate-internals", TRANSLATE_INTERNALS), ("history", HISTORY)] {
            for &(path, _) in paths {
                assert!(resources.copy_internal_page(host, path, &mut io::sink())?.is_some(), "{host}/{path}");
            }
            assert!(resources.copy_internal_page(host, "/", &mut io::sink())?.unwrap() > 0);
        }
        let inspector_files = ["inspector.html", "entrypoints/inspector/inspector.js",
            "application_tokens.css", "design_system_tokens.css"];
        let load = |name| -> io::Result<Vec<u8>> {
            let mut data = Vec::new();
            assert!(resources.copy_devtools_path(name, &mut data)?.is_some());
            assert!(!data.is_empty());
            Ok(data)
        };
        let sequential = inspector_files.map(load);
        std::thread::scope(|scope| -> io::Result<()> {
            let threads = inspector_files.map(|name| scope.spawn(move || load(name)));
            for (thread, expected) in threads.into_iter().zip(sequential) {
                assert_eq!(thread.join().unwrap()?, expected?);
            }
            Ok(())
        })?;
        for &(path, _) in DEVTOOLS_PATHS {
            assert!(resources.copy_devtools_path(path, &mut io::sink())?.is_some(), "{path}");
        }
        for &(path, _) in PATHS {
            let request_path = format!("/{path}");
            assert!(resources.copy_internal_page("resources", &request_path, &mut io::sink())?.is_some(), "{path}");
        }
        assert!(resources.copy_internal_page("resources", "/", &mut io::sink())?.is_none());
        let mut decoded = Vec::new();
        let (mut a, mut b) = (1u32, 0u32);
        let mut total = 0;
        let mut decoded_count = 0;
        for id in 0..=u16::MAX {
            decoded.clear();
            if let Some(size) = resources.copy_decoded(id, &mut decoded)? {
                assert_eq!(size, decoded.len() as u64);
                total += size;
                decoded_count += 1;
                for byte in id.to_le_bytes().iter().chain(&(size as u32).to_le_bytes()).chain(&decoded) {
                    a = (a + u32::from(*byte)) % 65521;
                    b = (b + a) % 65521;
                }
            }
        }
        // Independently decoded with Node's zlib gzip and Brotli implementations.
        let expected = if updated { (5778, 69863119, 0x124754cd) } else { (5767, 69708492, 0xf83de02b) };
        assert_eq!((decoded_count, total, b << 16 | a), expected);
        assert_eq!(russian.localized_string(105)?.as_deref(), Some("Настройки Яндекс\u{a0}Браузера"));
        for (name, original, current) in [
            ("browser_100_percent.pak", (808, 0x4ff09ce6), (809, 0x09669aa4)),
            ("browser_200_percent.pak", (808, 0x19fd28eb), (809, 0x29ff63eb)),
            ("resources.pak", (5767, 0xfc2f85f9), (5778, 0xf8e2fe7c)),
            ("Locales/ru.pak", (12400, 0xd6000700), (12423, 0xedff2eaf)),
        ] {
            let pack = Pack::open(root.join(name))?;
            let mut count = 0;
            let (mut a, mut b) = (1u32, 0u32);
            let mut buf = [0; 8192];
            let mut update = |slice: &[u8]| {
                for byte in slice {
                    a = (a + u32::from(*byte)) % 65521;
                    b = (b + a) % 65521;
                }
            };
            for id in 0..=u16::MAX {
                if let Some(mut resource) = pack.resource(id)? {
                    count += 1;
                    update(&id.to_le_bytes());
                    update(&(resource.limit() as u32).to_le_bytes());
                    while resource.limit() > 0 {
                        let n = resource.read(&mut buf)?;
                        if n == 0 {
                            return Err(io::ErrorKind::UnexpectedEof.into());
                        }
                        update(&buf[..n]);
                    }
                }
            }
            assert_eq!(
                (count, b << 16 | a),
                if updated { current } else { original },
                "{name}"
            );
        }
        Ok(())
    }
}

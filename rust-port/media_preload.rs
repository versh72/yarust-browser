//! Rust | browser.dll | Windows x64 | Yandex 26.11.2.1267
use std::io;

pub struct MediaPreload<'a> {
    graph: &'a [u8],
}

#[cfg(windows)]
pub struct InstalledMediaPreload {
    file: crate::mapped_file::View,
    graph_start: usize,
}

#[cfg(windows)]
impl InstalledMediaPreload {
    /// # Safety
    /// The installed file must remain immutable, including through pre-existing
    /// writable mappings, until this object is dropped.
    pub unsafe fn open(version_directory: &std::path::Path) -> io::Result<Self> {
        let path = version_directory.join("MEIPreload/preloaded_data.pb");
        let file = unsafe { crate::mapped_file::View::open(&path)? };
        let bytes = file.bytes();
        let graph_start = bytes.len() - MediaPreload::parse(bytes)?.graph.len();
        Ok(Self { file, graph_start })
    }

    pub fn list(&self) -> MediaPreload<'_> {
        MediaPreload {
            graph: &self.file.bytes()[self.graph_start..],
        }
    }
}

impl<'a> MediaPreload<'a> {
    /// Borrow the DAFSA payload from this build's single-field protobuf.
    pub fn parse(data: &'a [u8]) -> io::Result<Self> {
        let invalid = || io::Error::from(io::ErrorKind::InvalidData);
        let mut bytes = data.strip_prefix(&[10]).ok_or_else(invalid)?.iter();
        let mut length = 0u64;
        for shift in (0..64).step_by(7) {
            let byte = *bytes.next().ok_or_else(invalid)?;
            if shift == 63 && byte > 1 {
                return Err(invalid());
            }
            length |= u64::from(byte & 127) << shift;
            if byte < 128 {
                let graph = bytes.as_slice();
                return (length == graph.len() as u64)
                    .then_some(Self { graph })
                    .ok_or_else(invalid);
            }
        }
        Err(invalid())
    }

    /// The caller supplies the canonical origin host and its effective port.
    pub fn contains(&self, scheme: &str, host: &str, port: u16) -> bool {
        let default = match scheme {
            "http" => 80,
            "https" => 443,
            _ => return false,
        };
        let mut suffix = [0u8; 6];
        let mut start = suffix.len();
        if port != default {
            let mut value = port;
            loop {
                start -= 1;
                suffix[start] = b'0' + (value % 10) as u8;
                value /= 10;
                if value == 0 {
                    break;
                }
            }
            start -= 1;
            suffix[start] = b':';
        }
        match self.lookup(host.bytes().chain(suffix[start..].iter().copied())) {
            Some(0) => scheme == "https",
            Some(1) => true,
            _ => false,
        }
    }

    fn lookup(&self, mut key: impl Iterator<Item = u8>) -> Option<u8> {
        let mut wanted = key.next();
        let mut edges = 0usize;
        loop {
            let mut target = edges;
            let mut cursor = edges;
            loop {
                let header = *self.graph.get(cursor)?;
                cursor += 1;
                let width = match header & 0x60 {
                    0x60 => 2,
                    0x40 => 1,
                    _ => 0,
                };
                let mut delta = usize::from(header & if width == 0 { 63 } else { 31 });
                for _ in 0..width {
                    delta = (delta << 8) | usize::from(*self.graph.get(cursor)?);
                    cursor += 1;
                }
                if delta == 0 {
                    return None;
                }
                target = target.checked_add(delta)?;
                let mut label = *self.graph.get(target)?;
                if wanted.is_none() && label & 0xe0 == 0x80 {
                    return Some(label & 31);
                }
                if wanted == Some(label & 127) && label & 127 >= 32 {
                    loop {
                        wanted = key.next();
                        target += 1;
                        if label >= 128 {
                            break;
                        }
                        label = *self.graph.get(target)?;
                        if wanted.is_none() && label & 0xe0 == 0x80 {
                            return Some(label & 31);
                        }
                        if wanted != Some(label & 127) || label & 127 < 32 {
                            return None;
                        }
                    }
                    edges = target;
                    break;
                }
                if header >= 128 {
                    return None;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires installed Yandex Browser"]
    fn installed_media_origins() {
        let version = &crate::installed_dir();
        let data = std::fs::read(version.join("MEIPreload").join("preloaded_data.pb")).unwrap();
        let list = MediaPreload::parse(&data).unwrap();
        #[cfg(windows)]
        {
            let installed = unsafe { InstalledMediaPreload::open(version) }.unwrap();
            assert_eq!(installed.list().graph, list.graph);
            assert!(installed.list().contains("https", "www.youtube.com", 443));
        }
        assert!(list.contains("https", "www.youtube.com", 443));
        assert!(!list.contains("https", "www.youtube.com", 444));
        assert!(!list.contains("https", "absent.invalid", 443));
        assert!(MediaPreload::parse(&data[..data.len() - 1]).is_err());
    }
}

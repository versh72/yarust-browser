// Rust | browser.dll | Windows x64 | Yandex 26.11.2.1267, V8 15.4.80.20
use std::io::{self, ErrorKind};
use std::ops::Range;
pub(crate) const V8_VERSION: &str = "15.4.80.20";
#[path = "read_only_heap.rs"]
mod heap;
pub use heap::{Page, ReadOnlyHeap, Segment};
#[path = "v8_values.rs"]
mod values;
pub use values::Primitive;
#[cfg(windows)]
#[path = "mapped_snapshot.rs"]
mod mapped;
#[cfg(windows)]
pub use mapped::MappedSnapshot;

/// Borrows the caller's snapshot storage, including a read-only mapped view.
pub struct Snapshot<'a> {
    bytes: &'a [u8],
    payloads: [Range<usize>; 6],
}

fn invalid() -> io::Error {
    io::Error::new(ErrorKind::InvalidData, "invalid Yandex V8 context snapshot")
}

// The installed blob stores Adler-32 with both accumulators initialized to zero.
fn checksum(bytes: &[u8]) -> u32 {
    extend_checksum(0, bytes)
}

fn extend_checksum(seed: u32, bytes: &[u8]) -> u32 {
    let mut adler = simd_adler32::Adler32::from_checksum(seed);
    adler.write(bytes);
    adler.finish()
}

impl<'a> Snapshot<'a> {
    pub fn parse(bytes: &'a [u8]) -> io::Result<Self> {
        let header = bytes.get(..104).ok_or_else(invalid)?;
        let version = header[16..80].split(|&b| b == 0).next();
        if header[..4] != 3u32.to_le_bytes() || version != Some(V8_VERSION.as_bytes()) {
            return Err(invalid());
        }
        if u32::from_le_bytes(header[4..8].try_into().unwrap()) > 1 {
            return Err(invalid());
        }
        let mut start = header.len();
        let mut payloads = std::array::from_fn(|_| 0..0);
        for (index, range) in payloads.iter_mut().enumerate() {
            let end = if index == 5 {
                bytes.len()
            } else {
                let pos = 80 + index * 4;
                u32::from_le_bytes(header[pos..pos + 4].try_into().unwrap()) as usize
            };
            let section = bytes.get(start..end).ok_or_else(invalid)?;
            let prefix = section.get(..8).ok_or_else(invalid)?;
            let length = u32::from_le_bytes(prefix[4..].try_into().unwrap()) as usize;
            if prefix[..4] != 0xc0de06d3u32.to_le_bytes() || length != section.len() - 8 {
                return Err(invalid());
            }
            *range = start + 8..end;
            start = end;
        }
        let read_only = &bytes[header.len()..payloads[0].end];
        let read_only_sum = checksum(read_only);
        if header[12..16] != read_only_sum.to_le_bytes() {
            return Err(invalid());
        }
        // Join the two zero-seeded Adler sums. Every byte in the read-only
        // section contributes one more copy of the header's low sum to B.
        const MOD: u64 = 65521;
        let prefix = u64::from(checksum(&header[12..]));
        let section = u64::from(read_only_sum);
        let low = ((prefix & 0xffff) + (section & 0xffff)) % MOD;
        let high =
            ((prefix >> 16) + (section >> 16) + (read_only.len() as u64 % MOD) * (prefix & 0xffff))
                % MOD;
        let joined = ((high << 16) | low) as u32;
        let outer = extend_checksum(joined, &bytes[payloads[0].end..]);
        if header[8..12] != outer.to_le_bytes() {
            return Err(invalid());
        }
        Ok(Self { bytes, payloads })
    }

    pub fn section(&self, index: usize) -> Option<&'a [u8]> {
        self.payloads
            .get(index)
            .map(|range| &self.bytes[range.clone()])
    }

    pub fn read_only_heap(&self) -> io::Result<ReadOnlyHeap<'a>> {
        ReadOnlyHeap::parse(self.section(0).ok_or_else(invalid)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires installed 26.11.2.1267 or YANDEX_V8_SNAPSHOT"]
    fn installed_snapshot() -> io::Result<()> {
        let path = std::env::var_os("YANDEX_V8_SNAPSHOT").map(std::path::PathBuf::from)
            .unwrap_or_else(|| crate::installed_dir().join("v8_context_snapshot.bin"));
        let mut bytes = std::fs::read(&path)?;
        let snapshot = Snapshot::parse(&bytes)?;
        let heap = snapshot.read_only_heap()?;
        values::check_snapshot(&heap);
        assert_eq!(
            heap.pages().iter().map(|p| p.size).collect::<Vec<_>>(),
            [262128, 262128, 262128, 262128, 262128, 262128, 262072, 134784, 74504]
        );
        assert_eq!(
            heap.segments().iter().map(|s| s.data.len()).sum::<usize>(),
            366900
        );
        assert_eq!(heap.read(0, 0, 4), Some(&[0x9d, 4, 0, 0][..]));
        assert!(heap.read(0, 26452, 1).is_none());
        for s in heap.segments() {
            assert_eq!(
                heap.read(s.page, s.start, s.data.len()).unwrap().as_ptr(),
                s.data.as_ptr()
            );
        }
        #[cfg(windows)]
        {
            let mapped = unsafe { MappedSnapshot::open(&path)? };
            assert_eq!(mapped.read_only_heap()?, heap);
            std::thread::scope(|scope| {
                for index in 0..=6 {
                    let mapped = &mapped;
                    let expected = snapshot.section(index);
                    scope.spawn(move || assert_eq!(expected, mapped.section(index)));
                }
            });
        }
        for (index, length) in [367160, 126280, 14192, 51464, 103376, 95832]
            .into_iter()
            .enumerate()
        {
            assert_eq!(snapshot.section(index).unwrap().len(), length);
        }
        assert!(snapshot.section(6).is_none());
        assert!(Snapshot::parse(&bytes[..bytes.len() - 1]).is_err());
        let last = bytes.len() - 1;
        bytes[last] ^= 1;
        assert!(Snapshot::parse(&bytes).is_err());
        bytes[last] ^= 1;
        bytes[4] = 2;
        assert!(Snapshot::parse(&bytes).is_err());
        bytes[4] = 1;
        bytes[112] ^= 1;
        let outer = checksum(&bytes[12..]);
        bytes[8..12].copy_from_slice(&outer.to_le_bytes());
        assert!(Snapshot::parse(&bytes).is_err());
        bytes[80..84].fill(0);
        assert!(Snapshot::parse(&bytes).is_err());
        Ok(())
    }
}

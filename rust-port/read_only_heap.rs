//! V8 15.4.80.20 static-roots layout observed in v8_context_snapshot.bin.
//! This index borrows serialized segments. It never interprets a compressed
//! offset as a native address or pretends that omitted ranges contain zeros.
use super::invalid;
use std::io;

pub(super) const PAGE_STRIDE: u32 = 1 << 18;
const PAGE_COUNT: usize = 9;
const SEGMENT_COUNT: usize = 30;
const ALLOCATE_PAGE_AT: u8 = 1;
const SEGMENT: u8 = 2;
// Roots, finalize and trailing metadata/padding of this specific format.
const TRAILER: &[u8] = &[4, 5, 0x0d, 0x10, 10, 10, 10, 10];

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Page {
    pub compressed_offset: u32,
    pub size: u32,
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Segment<'a> {
    pub page: u32,
    pub start: u32,
    pub data: &'a [u8],
}

#[derive(Debug, PartialEq, Eq)]
pub struct ReadOnlyHeap<'a> {
    pages: [Page; PAGE_COUNT],
    segments: [Segment<'a>; SEGMENT_COUNT],
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> io::Result<&'a [u8]> {
        let (head, tail) = self.0.split_at_checked(n).ok_or_else(invalid)?;
        self.0 = tail;
        Ok(head)
    }

    fn expect(&mut self, opcode: u8) -> io::Result<()> {
        if self.take(1)?[0] != opcode {
            return Err(invalid());
        }
        Ok(())
    }

    fn uint30(&mut self) -> io::Result<u32> {
        let count = usize::from(self.0.first().ok_or_else(invalid)? & 3) + 1;
        let mut bytes = [0; 4];
        bytes[..count].copy_from_slice(self.take(count)?);
        Ok(u32::from_le_bytes(bytes) >> 2)
    }
}

impl<'a> ReadOnlyHeap<'a> {
    pub(super) fn parse(payload: &'a [u8]) -> io::Result<Self> {
        let mut r = Reader(payload);
        let mut pages = [Page::default(); PAGE_COUNT];
        for (index, page) in pages.iter_mut().enumerate() {
            r.expect(ALLOCATE_PAGE_AT)?;
            if r.uint30()? != index as u32 {
                return Err(invalid());
            }
            let size = r.uint30()?;
            let compressed_offset = u32::from_le_bytes(r.take(4)?.try_into().unwrap());
            if size == 0
                || size > PAGE_STRIDE - 16
                || size % 4 != 0
                || compressed_offset != index as u32 * PAGE_STRIDE
            {
                return Err(invalid());
            }
            *page = Page {
                compressed_offset,
                size,
            };
        }
        let mut segments = [Segment::default(); SEGMENT_COUNT];
        let mut next_page = 0;
        let mut last_end = 0;
        for segment in &mut segments {
            r.expect(SEGMENT)?;
            let page = r.uint30()?;
            let start = r.uint30()?;
            let len = r.uint30()?;
            let info = pages.get(page as usize).ok_or_else(invalid)?;
            let end = start + len; // Both operands have at most 30 bits.
            if len == 0 || (start | len) % 4 != 0 || end > info.size {
                return Err(invalid());
            }
            if page == next_page {
                if start != 0 {
                    return Err(invalid());
                }
                next_page += 1;
            } else if page + 1 != next_page || start < last_end {
                return Err(invalid());
            }
            last_end = end;
            *segment = Segment {
                page,
                start,
                data: r.take(len as usize)?,
            };
        }
        if next_page != PAGE_COUNT as u32 || r.0 != TRAILER {
            return Err(invalid());
        }
        Ok(Self { pages, segments })
    }

    pub fn pages(&self) -> &[Page] {
        &self.pages
    }

    pub fn segments(&self) -> &[Segment<'a>] {
        &self.segments
    }

    /// Read within one segment, relative to the page payload, excluding headers.
    /// A range crossing a gap or segment boundary has no single backing slice.
    pub fn read(&self, page: u32, start: u32, len: usize) -> Option<&'a [u8]> {
        let i = self
            .segments
            .partition_point(|s| (s.page, s.start) <= (page, start));
        let segment = self.segments.get(i.checked_sub(1)?)?;
        if segment.page != page || len == 0 {
            return None;
        }
        let offset = start.checked_sub(segment.start)? as usize;
        segment.data.get(offset..offset.checked_add(len)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Vec<u8> {
        let mut data = vec![];
        for page in 0..PAGE_COUNT as u32 {
            data.extend([1, (page * 4) as u8, 48 * 4]);
            data.extend((page * PAGE_STRIDE).to_le_bytes());
        }
        for page in 0..PAGE_COUNT as u8 {
            for block in 0..if page < 3 { 4 } else { 3 } {
                data.extend([2, page * 4, block * 32, 16, page, block, 0, 0]);
            }
        }
        data.extend(TRAILER);
        data
    }

    #[test]
    fn tagged_fields_respect_serialized_ranges() {
        use super::super::Primitive::*;
        let bytes = fixture();
        let mut heap = ReadOnlyHeap::parse(&bytes).unwrap();
        for (word, number) in [
            (0, 0.),
            (2, 1.),
            (0xfffffffe, -1.),
            (0x80000000, -1073741824.),
            (0x7ffffffe, 1073741823.),
        ] {
            assert_eq!(heap.primitive(word), Some(Number(number)));
        }
        assert_eq!(heap.primitive(0x11), None);
        let mut string = [0u8; 16];
        string[..4].copy_from_slice(&0x155u32.to_le_bytes());
        string[8] = 4;
        string[12..].copy_from_slice(b"abc\xff");
        heap.segments[0].data = &string;
        assert_eq!(heap.primitive(0x11), Some(Latin1(b"abc\xff")));
        let mut bad = string;
        bad[8..12].fill(0xff);
        heap.segments[0].data = &bad;
        assert_eq!(heap.primitive(0x11), None);
    }

    #[test]
    fn integer_widths() {
        for (length, value) in [
            (1usize, 63u32),
            (2, 16383),
            (3, 4194303),
            (4, (1 << 30) - 1),
        ] {
            let bytes = ((value << 2) | (length as u32 - 1)).to_le_bytes();
            assert_eq!(Reader(&bytes[..length]).uint30().unwrap(), value);
            for end in 0..length {
                assert!(Reader(&bytes[..end]).uint30().is_err());
            }
        }
    }

    #[test]
    fn borrowed_segments_and_gaps() {
        let data = fixture();
        let heap = ReadOnlyHeap::parse(&data).unwrap();
        assert_eq!(heap.read(8, 16, 2), Some(&[8, 2][..]));
        assert_eq!(heap.read(0, 0, 4).unwrap().as_ptr(), data[67..].as_ptr());
        for (page, start, len) in [
            (0, 3, 2),
            (0, 4, 1),
            (8, 20, 1),
            (9, 0, 1),
            (1, 1, usize::MAX),
            (0, 0, 0),
        ] {
            assert!(heap.read(page, start, len).is_none());
        }
    }

    #[test]
    fn rejects_truncation_overlaps_and_bad_pages() {
        let data = fixture();
        for end in 0..data.len() {
            assert!(ReadOnlyHeap::parse(&data[..end]).is_err());
        }
        for (index, value) in [
            (0, 0),
            (1, 4),
            (2, 0),
            (3, 1),
            (63, 4),
            (64, 36),
            (65, 16),
            (66, 0),
            (72, 8),
            (73, 0),
            (73, 192),
            (data.len() - 1, 0),
        ] {
            let mut bad = data.clone();
            bad[index] = value;
            assert!(ReadOnlyHeap::parse(&bad).is_err(), "index {index}");
        }
    }
}

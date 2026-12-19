//! Tagged fields in the observed read-only V8 15.4.80.20 snapshot.
//! Map and root offsets are specific to this static-roots build.
use super::{heap::PAGE_STRIDE, ReadOnlyHeap};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Primitive<'a> {
    Undefined,
    Null,
    Boolean(bool),
    Number(f64),
    /// Code units, not necessarily UTF-8.
    Latin1(&'a [u8]),
}

impl<'a> ReadOnlyHeap<'a> {
    /// Decode a known tagged field. This doesn't establish object boundaries
    /// for arbitrary offsets, nor resolve weak references or writable spaces.
    pub fn primitive(&self, tagged: u32) -> Option<Primitive<'a>> {
        if tagged & 1 == 0 {
            return Some(Primitive::Number(f64::from((tagged as i32) >> 1)));
        }
        if tagged & 3 != 1 {
            return None;
        }
        let page = tagged / PAGE_STRIDE;
        // The serialized page omits 16 bytes of header, and the low bit is a tag.
        let start = (tagged % PAGE_STRIDE).checked_sub(17)?;
        let header = self.read(page, start, 12)?;
        let map = u32::from_le_bytes(header[..4].try_into().ok()?);
        match map {
            0x515 => Some(Primitive::Number(f64::from_le_bytes(
                header[4..12].try_into().ok()?,
            ))),
            0x155 => {
                let length = u32::from_le_bytes(header[8..12].try_into().ok()?) as usize;
                let data = self.read(page, start, length.checked_add(12)?)?;
                Some(Primitive::Latin1(&data[12..]))
            }
            0x49d | 0x4c5 | 0x4ed => {
                let data = self.read(page, start, 28)?;
                let kind = u32::from_le_bytes(data[24..28].try_into().ok()?);
                match (tagged, map, kind) {
                    (0x11, 0x49d, 8) => Some(Primitive::Undefined),
                    (0x2d, 0x4c5, 6) => Some(Primitive::Null),
                    (0x55, 0x4ed, 0) => Some(Primitive::Boolean(false)),
                    (0x71, 0x4ed, 2) => Some(Primitive::Boolean(true)),
                    _ => None,
                }
            }
            _ => None,
        }
    }
}

#[cfg(test)]
pub(super) fn check_snapshot(heap: &ReadOnlyHeap<'_>) {
    use Primitive::*;
    for (tag, value) in [
        (0x11, Undefined),
        (0x2d, Null),
        (0x55, Boolean(false)),
        (0x71, Boolean(true)),
        (0x49, Latin1(b"")),
        (0x41d1, Latin1(b"Date")),
        (0x58f1, Latin1(b"UTC")),
        (0x2641, Latin1(b"Invalid Date")),
        (0x1a42b5, Latin1(b"toISOString")),
        (0x1a4451, Latin1(b"getTime")),
        (0x1a4479, Latin1(b"getTimezoneOffset")),
        (0xf91, Number(f64::INFINITY)),
        (0xf9d, Number(f64::NEG_INFINITY)),
        (0xfa9, Number(9007199254740991.0)),
    ] {
        assert_eq!(heap.primitive(tag), Some(value), "{tag:x}");
    }
    assert!(matches!(heap.primitive(0xf79), Some(Number(v)) if v.is_nan()));
    for tag in [1, 3, 0x13, 0x155, 0x30001, 0x40001, 0xfffffffd] {
        assert_eq!(heap.primitive(tag), None);
    }
}

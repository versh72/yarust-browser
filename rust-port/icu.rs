// Rust | browser.dll | Windows x64 | Yandex 26.11.2.1267, ICU 78
use std::io;

pub struct IcuPackage<'a> {
    body: &'a [u8],
    count: usize,
    names_end: usize,
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid browsericu.dat")
}

fn integer(bytes: &[u8]) -> usize {
    u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize
}

impl<'a> IcuPackage<'a> {
    pub fn parse(bytes: &'a [u8]) -> io::Result<Self> {
        let header = bytes.get(..24).ok_or_else(invalid)?;
        if header[2..4] != [0xda, 0x27] || header[8..18] != *b"\0\0\x02\0CmnD\x01\0" {
            return Err(invalid());
        }
        let start = u16::from_le_bytes([header[0], header[1]]) as usize;
        if start < header.len() { return Err(invalid()); }
        let body = bytes.get(start..).ok_or_else(invalid)?;
        let count = integer(body.get(..4).ok_or_else(invalid)?);
        if count == 0 || count > body.len().saturating_sub(4) / 8 {
            return Err(invalid());
        }
        let names_end = integer(&body[8..]);
        if !(4 + count * 8..=body.len()).contains(&names_end) { return Err(invalid()); }
        let package = Self { body, count, names_end };
        let mut previous = &[][..];
        let mut previous_start = names_end;
        for i in 0..count {
            let name = package.name(i).ok_or_else(invalid)?;
            let offset = package.start(i);
            if name <= previous || !(previous_start..=body.len()).contains(&offset) {
                return Err(invalid());
            }
            previous = name;
            previous_start = offset;
        }
        Ok(package)
    }

    fn name(&self, index: usize) -> Option<&'a [u8]> {
        let offset = integer(&self.body[4 + index * 8..]);
        if offset < 4 + self.count * 8 { return None; }
        let tail = self.body.get(offset..self.names_end)?;
        Some(&tail[..tail.iter().position(|&b| b == 0)?])
    }

    fn start(&self, index: usize) -> usize {
        integer(&self.body[8 + index * 8..])
    }

    /// Returns the original entry, including package alignment padding.
    pub fn entry(&self, name: &str) -> Option<&'a [u8]> {
        let mut range = 0..self.count;
        while range.start < range.end {
            let i = range.start + (range.end - range.start) / 2;
            match self.name(i)?.cmp(name.as_bytes()) {
                std::cmp::Ordering::Less => range.start = i + 1,
                std::cmp::Ordering::Greater => range.end = i,
                std::cmp::Ordering::Equal => {
                    let end = if i + 1 == self.count { self.body.len() } else { self.start(i + 1) };
                    return self.body.get(self.start(i)..end);
                }
            }
        }
        None
    }
}

#[cfg(windows)]
pub struct MappedIcuPackage {
    view: crate::mapped_file::View,
    body_start: usize,
    count: usize,
    names_end: usize,
}

#[cfg(windows)]
impl MappedIcuPackage {
    /// # Safety
    /// The backing file must remain immutable, including through existing mappings.
    pub unsafe fn open(path: &std::path::Path) -> io::Result<Self> {
        let view = crate::mapped_file::View::open(path)?;
        let package = IcuPackage::parse(view.bytes())?;
        let body_start = view.bytes().len() - package.body.len();
        Ok(Self { body_start, count: package.count, names_end: package.names_end, view })
    }

    /// Resolves an exact string path in a pooled locale bundle, borrowing mapped UTF-16LE.
    pub fn string_at(&self, bundle_name: &str, path: &[ResourceStep<'_>]) -> io::Result<Option<&[u8]>> {
        let Some(bundle) = self.entry(bundle_name) else { return Ok(None) };
        let directory = bundle_name.rsplit_once('/').ok_or_else(invalid)?.0;
        let pool_name = match directory {
            "icudt78l" => "icudt78l/pool.res",
            "icudt78l/curr" => "icudt78l/curr/pool.res",
            "icudt78l/lang" => "icudt78l/lang/pool.res",
            "icudt78l/region" => "icudt78l/region/pool.res",
            "icudt78l/unit" => "icudt78l/unit/pool.res",
            "icudt78l/zone" => "icudt78l/zone/pool.res",
            _ => return Err(invalid()),
        };
        let pool = self.entry(pool_name).ok_or_else(invalid)?;
        let root = resource_body(bundle)?.get(..4).ok_or_else(invalid)?;
        let mut handle = integer(root) as u32;
        for step in path {
            let item = match step {
                ResourceStep::Key(name) => table_resource(bundle, pool, handle, name)?,
                ResourceStep::Index(index) => array_item(bundle, handle, *index)?,
            };
            let Some(item) = item else { return Ok(None) };
            handle = item;
        }
        resource_string_bytes(bundle, pool, handle).map(Some)
    }
    pub fn entry(&self, name: &str) -> Option<&[u8]> {
        IcuPackage {
            body: &self.view.bytes()[self.body_start..],
            count: self.count,
            names_end: self.names_end,
        }.entry(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires installed Yandex Browser"]
    fn installed_icu_package() -> io::Result<()> {
        let path = &crate::installed_dir().join("browsericu.dat");
        let bytes = std::fs::read(path)?;
        #[cfg(windows)]
        let mapped = unsafe { MappedIcuPackage::open(path)? };
        let package = IcuPackage::parse(&bytes)?;
        assert_eq!(package.count, 2360);
        let zoneinfo = package.entry("icudt78l/zoneinfo64.res").unwrap();
        let zones = pooled_root_resource(zoneinfo, &[], "Zones")?.unwrap();
        let names = pooled_root_resource(zoneinfo, &[], "Names")?.unwrap();
        let mut found = false;
        for index in 0..639 {
            let item = array_item(zoneinfo, names, index)?.unwrap();
            let name = resource_string_bytes(zoneinfo, &[], item)?;
            let units: Vec<_> = name.chunks_exact(2).map(|w| u16::from_le_bytes([w[0], w[1]])).collect();
            let name = String::from_utf16(&units).unwrap();
            found |= name == "Europe/Moscow";
            let mut expected = array_item(zoneinfo, zones, index)?.unwrap();
            if expected >> 28 == 7 {
                expected = array_item(zoneinfo, zones, (expected & 0x0fff_ffff) as usize)?.unwrap();
            }
            assert_eq!(zone_record(zoneinfo, &name)?, Some(expected));
            let mut saw_self = false;
            for equivalent in equivalent_zone_names(zoneinfo, expected)? {
                let bytes = equivalent?;
                let units = bytes.chunks_exact(2).map(|w| u16::from_le_bytes([w[0], w[1]]));
                let alias = String::from_utf16(&units.collect::<Vec<_>>()).unwrap();
                assert_eq!(zone_record(zoneinfo, &alias)?, Some(expected));
                saw_self |= alias == name;
            }
            if name == "US/Eastern" { assert!(saw_self); }
            let offsets: Vec<_> = zone_offset_types(zoneinfo, expected)?.collect();
            let mut last_time = None;
            for (time, kind) in zone_transitions(zoneinfo, expected)? {
                assert!(last_time.is_none_or(|previous| previous < time));
                assert!(usize::from(kind) < offsets.len());
                last_time = Some(time);
            }
            assert!(!offsets.is_empty());
            match name.as_str() {
                "Etc/UTC" => assert_eq!(offsets, [(0, 0)]),
                "Etc/GMT+5" => assert_eq!(offsets, [(-18000, 0)]),
                "Europe/Moscow" => assert!(offsets.contains(&(10800, 0))),
                "America/New_York" => {
                    assert!(offsets.contains(&(-18000, 3600)));
                    // 2000-04-02 at 07:00 UTC, the spring transition.
                    assert_eq!(explicit_zone_offset(zoneinfo, expected, 954_658_799)?, Some((-18000, 0)));
                    assert_eq!(explicit_zone_offset(zoneinfo, expected, 954_658_800)?, Some((-18000, 3600)));
                    assert_eq!(explicit_zone_offset(zoneinfo, expected, i64::MAX)?, None);
                    assert_eq!(zone_offset(zoneinfo, expected, 1710053999)?, (-18000, 0));
                    assert_eq!(zone_offset(zoneinfo, expected, 1710054000)?, (-18000, 3600));
                }
                "Australia/Lord_Howe" => {
                    assert_eq!(zone_offset(zoneinfo, expected, 1704067200)?, (37800, 1800));
                    assert_eq!(zone_offset(zoneinfo, expected, 1719792000)?, (37800, 0));
                }
                _ => {}
            }
        }
        assert!(found);
        for (zone, region) in [("Europe/Moscow", "RU"), ("US/Eastern", "US"), ("Etc/UTC", "001")] {
            let bytes = zone_region(zoneinfo, zone)?.unwrap();
            assert!(bytes.chunks_exact(2).map(|w| u16::from_le_bytes([w[0], w[1]]))
                .eq(region.encode_utf16()));
        }
        assert_eq!(zone_region(zoneinfo, "Unknown/City")?, None);
        assert_eq!(zone_record(zoneinfo, "Unknown/City")?, None);
        assert_eq!(zones, 0x80008d2d);
        assert_eq!(array_item(zoneinfo, zones, 0)?, Some(0x70000166));
        assert!(array_item(zoneinfo, zones, 638)?.is_some());
        assert_eq!(array_item(zoneinfo, zones, 639)?, None);
        for i in 0..package.count {
            let name = std::str::from_utf8(package.name(i).unwrap()).unwrap();
            #[cfg(windows)]
            assert_eq!(package.entry(name), mapped.entry(name));
            assert_eq!(package.entry(name).unwrap()[2..4], [0xda, 0x27]);
        }
        assert_eq!(&package.entry("icudt78l/ru.res").unwrap()[12..16], b"ResB");
        let ru = package.entry("icudt78l/ru.res").unwrap();
        let pool = package.entry("icudt78l/pool.res").unwrap();
        assert_eq!(pooled_root_resource(ru, pool, "calendar")?, Some(0x200018ec));
        assert_eq!(pooled_root_resource(ru, pool, "delimiters")?, Some(0x50002c3b));
        assert_eq!(pooled_root_resource(ru, pool, "missing")?, None);
        let handle = pooled_root_resource(ru, pool, "ExemplarCharactersIndex")?.unwrap();
        let delimiters = pooled_root_resource(ru, pool, "delimiters")?.unwrap();
        for (key, quote) in [("quotationStart", '«'), ("quotationEnd", '»')] {
            let item = table_resource(ru, pool, delimiters, key)?.unwrap();
            assert_eq!(resource_string_bytes(ru, pool, item)?, (quote as u16).to_le_bytes());
        }
        let mut months = pooled_root_resource(ru, pool, "calendar")?.unwrap();
        for key in ["gregorian", "monthNames", "format", "wide"] {
            months = table_resource(ru, pool, months, key)?.unwrap();
        }
        let expected = ["января", "февраля", "марта", "апреля", "мая", "июня",
                        "июля", "августа", "сентября", "октября", "ноября", "декабря"];
        for (index, name) in expected.iter().enumerate() {
            let item = array16_item(ru, months, index)?.unwrap();
            let bytes = resource_string_bytes(ru, pool, item)?;
            assert!(bytes.chunks_exact(2).map(|w| u16::from_le_bytes([w[0], w[1]])).eq(name.encode_utf16()));
        }
        #[cfg(windows)]
        {
            use ResourceStep::{Key, Index};
            for (file, path, expected) in [
                ("icudt78l/region/ru.res", [Key("Countries"), Key("RU")], "Россия"),
                ("icudt78l/lang/ru.res", [Key("Languages"), Key("ru")], "русский"),
            ] {
                let found = mapped.string_at(file, &path)?.unwrap();
                assert!(found.chunks_exact(2).map(|w| u16::from_le_bytes([w[0], w[1]])).eq(expected.encode_utf16()));
            }
            let currency = mapped.string_at("icudt78l/curr/ru.res", &[Key("Currencies"), Key("RUB"), Index(0)])?.unwrap();
            assert!(currency.chunks_exact(2).map(|w| u16::from_le_bytes([w[0], w[1]])).eq("₽".encode_utf16()));
            let mut path = [Key("calendar"), Key("gregorian"), Key("monthNames"), Key("format"), Key("wide"), Index(0)];
            for (index, name) in expected.iter().enumerate() {
                path[5] = Index(index);
                let found = mapped.string_at("icudt78l/ru.res", &path)?.unwrap();
                assert!(found.chunks_exact(2).map(|w| u16::from_le_bytes([w[0], w[1]])).eq(name.encode_utf16()));
                assert!(mapped.view.bytes().as_ptr_range().contains(&found.as_ptr()));
            }
            path[5] = Index(12);
            assert!(mapped.string_at("icudt78l/ru.res", &path)?.is_none());
        }
        assert_eq!(array16_item(ru, months, 12)?, None);
        let alphabet = resource_string_bytes(ru, pool, handle)?;
        let units: Vec<_> = alphabet.chunks_exact(2).map(|w| u16::from_le_bytes([w[0], w[1]])).collect();
        let text = String::from_utf16(&units).unwrap();
        assert!(text.starts_with("[А Б В Г Д"));
        assert!(text.ends_with("Ю Я]"));
        assert!(resource_string_bytes(ru, pool, 0x6fff_ffff).is_err());
        assert!(pooled_root_resource(ru, ru, "calendar").is_err());
        assert!(package.entry("missing").is_none());
        Ok(())
    }
}
fn resource_body(bytes: &[u8]) -> io::Result<&[u8]> {
    let header = bytes.get(..24).ok_or_else(invalid)?;
    if header[2..4] != [0xda, 0x27] || header[8..16] != *b"\0\0\x02\0ResB"
        || !matches!(header[16], 2 | 3) {
        return Err(invalid());
    }
    let start = u16::from_le_bytes([header[0], header[1]]) as usize;
    if start < 24 { return Err(invalid()); }
    let body = bytes.get(start..).ok_or_else(invalid)?;
    let indexes = body.get(..32).ok_or_else(invalid)?;
    if !matches!((header[16], indexes[4]), (2, 7) | (3, 8)) { return Err(invalid()); }
    let length = integer(&indexes[16..]) * 4;
    if length < (1 + usize::from(indexes[4])) * 4 { return Err(invalid()); }
    body.get(..length).ok_or_else(invalid)
}

/// Looks up a type-2 root table entry in an ICU 3.x resource bundle with pooled keys.
pub fn pooled_root_resource(bundle: &[u8], pool: &[u8], key: &str) -> io::Result<Option<u32>> {
    let root = resource_body(bundle)?.get(..4).ok_or_else(invalid)?;
    table_resource(bundle, pool, integer(root) as u32, key)
}

pub fn table_resource(bundle: &[u8], pool: &[u8], handle: u32, key: &str) -> io::Result<Option<u32>> {
    find_table_resource(bundle, pool, handle, |name| name.cmp(key.as_bytes()))
}

fn find_table_resource(
    bundle: &[u8], pool: &[u8], handle: u32,
    compare: impl Fn(&[u8]) -> std::cmp::Ordering,
) -> io::Result<Option<u32>> {
    let body = resource_body(bundle)?;
    let keys_start = (1 + usize::from(body[4])) * 4;
    let header = body.get(..keys_start).ok_or_else(invalid)?;
    let local_end = integer(&header[8..]) * 4;
    let local_keys = body.get(keys_start..local_end).ok_or_else(invalid)?;
    let pool_keys = if header[24] & 4 != 0 {
        let shared = resource_body(pool)?;
        let shared_header = shared.get(..36).ok_or_else(invalid)?;
        if shared_header[24] & 2 == 0 || header.get(32..36) != Some(&shared_header[32..36]) {
            return Err(invalid());
        }
        shared.get(36..integer(&shared_header[8..]) * 4).ok_or_else(invalid)?
    } else {
        &[]
    };
    let index = (handle & 0x0fff_ffff) as usize;
    let compact = handle >> 28 == 5;
    let table = match handle >> 28 {
        2 => body.get(index * 4..),
        5 => body.get(local_end..integer(&header[28..]) * 4).and_then(|units| units.get(index * 2..)),
        _ => return Err(invalid()),
    }.ok_or_else(invalid)?;
    let count = u16::from_le_bytes(table.get(..2).ok_or_else(invalid)?.try_into().unwrap()) as usize;
    let offsets = table.get(2..2 + 2 * count).ok_or_else(invalid)?;
    let width = if compact { 2 } else { 4 };
    let values_start = (2 + 2 * count).next_multiple_of(width);
    let values = table.get(values_start..values_start + width * count).ok_or_else(invalid)?;
    let mut low = 0;
    let mut high = count;
    while low < high {
        let middle = low + (high - low) / 2;
        let offset = &offsets[middle * 2..middle * 2 + 2];
        let offset = u16::from_le_bytes(offset.try_into().unwrap()) as usize;
        let name = if local_keys.is_empty() {
            pool_keys.get(offset..)
        } else if offset < local_end {
            local_keys.get(offset.checked_sub(keys_start).ok_or_else(invalid)?..)
        } else {
            pool_keys.get(offset - local_end..)
        }.ok_or_else(invalid)?;
        let end = name.iter().position(|&b| b == 0).ok_or_else(invalid)?;
        match compare(&name[..end]) {
            std::cmp::Ordering::Less => { low = middle + 1; continue; }
            std::cmp::Ordering::Greater => { high = middle; continue; }
            std::cmp::Ordering::Equal => {}
        }
        let value = &values[middle * width..middle * width + width];
        {
            if compact {
                return compact_string_handle(header, value).map(Some);
            }
            return Ok(Some(u32::from_le_bytes(value.try_into().unwrap())));
        }
    }
    Ok(None)
}
/// Borrows the UTF-16LE payload of an ICU string-v2 resource.
pub fn resource_string_bytes<'a>(bundle: &'a [u8], pool: &'a [u8], handle: u32) -> io::Result<&'a [u8]> {
    if handle >> 28 != 6 { return Err(invalid()); }
    let body = resource_body(bundle)?;
    let offset = (handle & 0x0fff_ffff) as usize;
    let (source, index) = if body[24] & 4 == 0 {
        (body, offset)
    } else {
        let shared = resource_body(pool)?;
        if shared[24] & 2 == 0 || body.get(32..36).ok_or_else(invalid)? != shared.get(32..36).ok_or_else(invalid)? {
            return Err(invalid());
        }
        let limit = (integer(&body[4..]) >> 8) | ((integer(&body[24..]) & 0xf000) << 12);
        if offset < limit { (shared, offset) } else { (body, offset - limit) }
    };
    let units = source.get(integer(&source[8..]) * 4..integer(&source[28..]) * 4).ok_or_else(invalid)?;
    let bytes = units.get(index * 2..).ok_or_else(invalid)?;
    let word = |pos: usize| -> io::Result<usize> {
        Ok(u16::from_le_bytes(bytes.get(pos..pos + 2).ok_or_else(invalid)?.try_into().unwrap()) as usize)
    };
    let first = word(0)?;
    let (start, length) = match first {
        0xdc00..=0xdfee => (2, first - 0xdc00),
        0xdfef..=0xdffe => (4, ((first - 0xdfef) << 16) | word(2)?),
        0xdfff => (6, (word(2)? << 16) | word(4)?),
        _ => (0, bytes.chunks_exact(2).position(|w| w == [0, 0]).ok_or_else(invalid)?),
    };
    bytes.get(start..start + length * 2).ok_or_else(invalid)
}

fn compact_string_handle(header: &[u8], value: &[u8]) -> io::Result<u32> {
    let offset = u16::from_le_bytes(value.try_into().unwrap()) as usize;
    let compact_limit = integer(&header[24..]) >> 16;
    let full_limit = (integer(&header[4..]) >> 8) | ((integer(&header[24..]) & 0xf000) << 12);
    let full = if offset < compact_limit { offset } else { full_limit + offset - compact_limit };
    if full > 0x0fff_ffff { return Err(invalid()); }
    Ok(0x6000_0000 | full as u32)
}

/// Returns the string handle at a zero-based index of an ICU array16 resource.
pub fn array16_item(bundle: &[u8], handle: u32, index: usize) -> io::Result<Option<u32>> {
    if handle >> 28 != 9 { return Err(invalid()); }
    let body = resource_body(bundle)?;
    let header = body.get(..36).ok_or_else(invalid)?;
    let units = body.get(integer(&header[8..]) * 4..integer(&header[28..]) * 4).ok_or_else(invalid)?;
    let start = (handle as usize & 0x0fff_ffff) * 2;
    let array = units.get(start..).ok_or_else(invalid)?;
    let count = u16::from_le_bytes(array.get(..2).ok_or_else(invalid)?.try_into().unwrap()) as usize;
    let values = array.get(2..2 + 2 * count).ok_or_else(invalid)?;
    if index >= count { return Ok(None); }
    compact_string_handle(header, &values[2 * index..2 * index + 2]).map(Some)
}
/// Resolves an element of either on-disk array representation.
pub fn array_item(bundle: &[u8], handle: u32, index: usize) -> io::Result<Option<u32>> {
    match handle >> 28 {
        9 => array16_item(bundle, handle, index),
        8 => {
            let body = resource_body(bundle)?;
            let offset = (handle as usize & 0x0fff_ffff) * 4;
            if offset == 0 { return Ok(None); }
            let array = body.get(offset..).ok_or_else(invalid)?;
            let count = integer(array.get(..4).ok_or_else(invalid)?);
            let entries = array[4..].get(..count.checked_mul(4).ok_or_else(invalid)?).ok_or_else(invalid)?;
            if index >= count { return Ok(None); }
            Ok(Some(integer(&entries[index * 4..]) as u32))
        }
        _ => Err(invalid()),
    }
}

pub enum ResourceStep<'a> {
    Key(&'a str),
    Index(usize),
}

fn counted_resource(bundle: &[u8], handle: u32, kind: u32, width: usize) -> io::Result<&[u8]> {
    if handle >> 28 != kind { return Err(invalid()); }
    let body = resource_body(bundle)?;
    let offset = (handle as usize & 0x0fff_ffff) * 4;
    if offset == 0 { return Ok(&[]); }
    let vector = body.get(offset..).ok_or_else(invalid)?;
    let count = integer(vector.get(..4).ok_or_else(invalid)?);
    vector[4..].get(..count.checked_mul(width).ok_or_else(invalid)?).ok_or_else(invalid)
}

/// Enumerates explicitly stored transitions as Unix seconds and offset-type indices.
pub fn zone_transitions(bundle: &[u8], record: u32) -> io::Result<impl Iterator<Item = (i64, u8)> + '_> {
    let field = |key, kind, width| match table_resource(bundle, &[], record, key)? {
        Some(handle) => counted_resource(bundle, handle, kind, width),
        None => Ok(&[][..]),
    };
    let before = field("transPre32", 14, 4)?;
    let middle = field("trans", 14, 4)?;
    let after = field("transPost32", 14, 4)?;
    let types = field("typeMap", 1, 1)?;
    if before.len() % 8 != 0 || after.len() % 8 != 0 ||
        before.len()/8 + middle.len()/4 + after.len()/8 != types.len() { return Err(invalid()); }
    let wide = |pair: &[u8]| {
        let high = i32::from_le_bytes(pair[..4].try_into().unwrap());
        let low = u32::from_le_bytes(pair[4..].try_into().unwrap());
        (i64::from(high) << 32) | i64::from(low)
    };
    let times = before.chunks_exact(8).map(wide)
        .chain(middle.chunks_exact(4).map(|w| i64::from(i32::from_le_bytes(w.try_into().unwrap()))))
        .chain(after.chunks_exact(8).map(wide));
    Ok(times.zip(types.iter().copied()))
}

/// Iterates the zone's (standard offset, daylight adjustment) pairs in seconds.
pub fn zone_offset_types(bundle: &[u8], record: u32) -> io::Result<impl ExactSizeIterator<Item = (i32, i32)> + '_> {
    let handle = table_resource(bundle, &[], record, "typeOffsets")?.ok_or_else(invalid)?;
    let data = counted_resource(bundle, handle, 14, 4)?;
    if data.is_empty() || data.len() % 8 != 0 { return Err(invalid()); }
    Ok(data.chunks_exact(8).map(|pair| (
        i32::from_le_bytes(pair[..4].try_into().unwrap()),
        i32::from_le_bytes(pair[4..].try_into().unwrap()),
    )))
}

/// Returns the explicit or initial offset, or None once recurring rules take over.
pub fn explicit_zone_offset(bundle: &[u8], record: u32, unix_seconds: i64) -> io::Result<Option<(i32, i32)>> {
    if let Some(year) = table_resource(bundle, &[], record, "finalYear")? {
        if year >> 28 != 7 { return Err(invalid()); }
        let year = i64::from(((year << 4) as i32) >> 4);
        // Gregorian days through December 31 of the preceding year.
        let prior = year - 1;
        let days = 365 * prior + prior.div_euclid(4) - prior.div_euclid(100)
            + prior.div_euclid(400) - 719_162;
        if unix_seconds >= days * 86_400 { return Ok(None); }
    }
    let mut kind = 0;
    for (time, next) in zone_transitions(bundle, record)? {
        if time > unix_seconds { break; }
        kind = usize::from(next);
    }
    zone_offset_types(bundle, record)?.nth(kind).map(Some).ok_or_else(invalid)
}

/// Returns standard and daylight offsets in seconds using historical and recurring rules.
pub fn zone_offset(bundle: &[u8], record: u32, timestamp: i64) -> io::Result<(i32, i32)> {
    if let Some(offset) = explicit_zone_offset(bundle, record, timestamp)? { return Ok(offset); }
    let field = |key| table_resource(bundle, &[], record, key)?.ok_or_else(invalid);
    let raw = field("finalRaw")?;
    if raw >> 28 != 7 { return Err(invalid()); }
    let raw = ((raw << 4) as i32) >> 4;
    let id = resource_string_bytes(bundle, &[], field("finalRule")?)?;
    let rules = pooled_root_resource(bundle, &[], "Rules")?.ok_or_else(invalid)?;
    // ICU table keys are invariant ASCII. Compare directly with the mapped UTF-16 rule ID.
    let rule = find_table_resource(bundle, &[], rules, |name| {
        name.iter().copied().map(u16::from)
            .cmp(id.chunks_exact(2).map(|unit| u16::from_le_bytes([unit[0], unit[1]])))
    })?.ok_or_else(invalid)?;
    let data = counted_resource(bundle, rule, 14, 4)?;
    if data.len() != 44 { return Err(invalid()); }
    let words: [i32; 11] = std::array::from_fn(|i| i32::from_le_bytes(data[i*4..i*4+4].try_into().unwrap()));
    let local_day = (i128::from(timestamp) + i128::from(raw)).div_euclid(86400) as i64;
    let january = |year: i64| {
        let y = year - 1;
        365*y + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) - 719162
    };
    let mut year = 1970 + (local_day * 400).div_euclid(146097);
    while january(year) > local_day { year -= 1; }
    while january(year+1) <= local_day { year += 1; }
    let transition = |r: &[i32], previous_dst: i32| -> io::Result<i128> {
        let leap = january(year+1) - january(year) == 366;
        let lengths = [31, if leap {29} else {28},31,30,31,30,31,31,30,31,30,31];
        let month = r[0] as usize;
        let length = *lengths.get(month).ok_or_else(invalid)?;
        let first = january(year) + lengths[..month].iter().sum::<i64>();
        let day = i64::from(r[1]);
        let weekday = i64::from(r[2]);
        let dow = |d: i64| (first + d - 1 + 4).rem_euclid(7) + 1;
        let date = match (day, weekday) {
            (_, 0) => day,
            (1.., 1..=7) => 1 + (weekday-dow(1)).rem_euclid(7) + (day-1)*7,
            (..=-1, 1..=7) => length - (dow(length)-weekday).rem_euclid(7) + (day+1)*7,
            (1.., -7..=-1) => day + (-weekday-dow(day)).rem_euclid(7),
            (..=-1, -7..=-1) => -day - (dow(-day)+weekday).rem_euclid(7),
            _ => return Err(invalid()),
        };
        let correction = match r[4] {
            0 => i64::from(raw) + i64::from(previous_dst),
            1 => i64::from(raw),
            2 => 0,
            _ => return Err(invalid()),
        };
        Ok(i128::from(first+date-1)*86400 + i128::from(r[3]) - i128::from(correction))
    };
    let start = transition(&words[..5], 0)?;
    let end = transition(&words[5..10], words[10])?;
    let now = i128::from(timestamp);
    let active = if start < end { start <= now && now < end } else { now >= start || now < end };
    Ok((raw, if active { words[10] } else { 0 }))
}

fn zone_index(bundle: &[u8], name: &str, zones: u32) -> io::Result<Option<usize>> {
    let names = pooled_root_resource(bundle, &[], "Names")?.ok_or_else(invalid)?;
    if zones >> 28 != 8 { return Err(invalid()); }
    let body = resource_body(bundle)?;
    let start = (zones as usize & 0x0fff_ffff) * 4;
    let mut high = integer(body.get(start..start + 4).ok_or_else(invalid)?);
    let mut low = 0;
    while low < high {
        let middle = low + (high - low) / 2;
        let handle = array_item(bundle, names, middle)?.ok_or_else(invalid)?;
        let bytes = resource_string_bytes(bundle, &[], handle)?;
        let units = bytes.chunks_exact(2).map(|w| u16::from_le_bytes([w[0], w[1]]));
        match units.cmp(name.encode_utf16()) {
            std::cmp::Ordering::Less => low = middle + 1,
            std::cmp::Ordering::Greater => high = middle,
            std::cmp::Ordering::Equal => return Ok(Some(middle)),
        }
    }
    Ok(None)
}

/// Finds the rules table for a zone or alias in the installed zoneinfo64 bundle.
pub fn zone_record(bundle: &[u8], name: &str) -> io::Result<Option<u32>> {
    let zones = pooled_root_resource(bundle, &[], "Zones")?.ok_or_else(invalid)?;
    let Some(index) = zone_index(bundle, name, zones)? else { return Ok(None) };
    let mut record = array_item(bundle, zones, index)?.ok_or_else(invalid)?;
    if record >> 28 == 7 {
        record = array_item(bundle, zones, (record & 0x0fff_ffff) as usize)?.ok_or_else(invalid)?;
    }
    if record >> 28 != 2 { return Err(invalid()); }
    Ok(Some(record))
}

/// Iterates the UTF-16LE names explicitly linked by this zone record, in package order.
pub fn equivalent_zone_names(bundle: &[u8], record: u32) -> io::Result<impl ExactSizeIterator<Item = io::Result<&[u8]>>> {
    let names = pooled_root_resource(bundle, &[], "Names")?.ok_or_else(invalid)?;
    let indices = match table_resource(bundle, &[], record, "links")? {
        Some(links) => counted_resource(bundle, links, 14, 4)?,
        None => &[],
    };
    Ok(indices.chunks_exact(4).map(move |word| {
        let value = array_item(bundle, names, integer(word))?.ok_or_else(invalid)?;
        resource_string_bytes(bundle, &[], value)
    }))
}

/// Borrows the UTF-16LE region code for this zone ID, preserving alias-specific regions.
pub fn zone_region<'a>(bundle: &'a [u8], name: &str) -> io::Result<Option<&'a [u8]>> {
    let zones = pooled_root_resource(bundle, &[], "Zones")?.ok_or_else(invalid)?;
    let Some(index) = zone_index(bundle, name, zones)? else { return Ok(None) };
    let regions = pooled_root_resource(bundle, &[], "Regions")?.ok_or_else(invalid)?;
    let value = array_item(bundle, regions, index)?.ok_or_else(invalid)?;
    resource_string_bytes(bundle, &[], value).map(Some)
}

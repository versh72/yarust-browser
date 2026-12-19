// Rust | browser.dll | Windows x64 | Yandex 26.11.2.1267 UI configuration
use std::io::{self, ErrorKind};

fn invalid() -> io::Error {
    io::Error::new(ErrorKind::InvalidData, "invalid Yandex icon package")
}

fn integer(input: &mut &[u8]) -> io::Result<u64> {
    let mut value = 0;
    for shift in (0..64).step_by(7) {
        let (&byte, rest) = input.split_first().ok_or_else(invalid)?;
        *input = rest;
        if shift == 63 && byte > 1 {
            return Err(invalid());
        }
        value |= u64::from(byte & 127) << shift;
        if byte < 128 {
            return Ok(value);
        }
    }
    Err(invalid())
}

fn bytes<'a>(input: &mut &'a [u8], tag: u64) -> io::Result<&'a [u8]> {
    if integer(input)? != tag {
        return Err(invalid());
    }
    let size = usize::try_from(integer(input)?).map_err(|_| invalid())?;
    let (field, rest) = input.split_at_checked(size).ok_or_else(invalid)?;
    *input = rest;
    Ok(field)
}

fn name<'a>(input: &mut &'a [u8], tag: u64) -> io::Result<&'a str> {
    std::str::from_utf8(bytes(input, tag)?).map_err(|_| invalid())
}

pub struct Icon<'a> {
    pub name: &'a str,
    pub symbol: &'a str,
    pub width: u64,
    pub height: u64,
    variants: &'a [u8],
}

pub struct IconVariant<'a> {
    pub scale_percent: Option<u64>,
    pub width: u64,
    pub height: u64,
    pub commands: &'a [u8],
    arguments: &'a [u8],
}

impl<'a> IconVariant<'a> {
    pub fn parse(mut input: &'a [u8]) -> io::Result<Self> {
        let scale_percent = if input.first() == Some(&8) {
            integer(&mut input)?;
            Some(integer(&mut input)?)
        } else {
            None
        };
        if integer(&mut input)? != 16 {
            return Err(invalid());
        }
        let width = integer(&mut input)?;
        if integer(&mut input)? != 24 {
            return Err(invalid());
        }
        let height = integer(&mut input)?;
        let commands = bytes(&mut input, 42)?;
        let arguments = bytes(&mut input, 50)?;
        let mut expected = 0usize;
        let mut fours = 0usize;
        let mut eighteens = 0usize;
        for opcode in commands {
            let count = match opcode {
                0 => 7,
                6 => 6,
                8 | 9 => 2,
                11 => 4,
                5 | 10 | 26 => 0,
                // In this release 4 and 18 always occur equally often.
                // Their combined arity is one; individual arities are unresolved.
                4 => {
                    fours += 1;
                    1
                }
                18 => {
                    eighteens += 1;
                    0
                }
                _ => return Err(invalid()),
            };
            expected = expected.checked_add(count).ok_or_else(invalid)?;
        }
        if fours != eighteens
            || expected.checked_mul(4) != Some(arguments.len())
            || !input.is_empty()
        {
            return Err(invalid());
        }
        Ok(Self {
            scale_percent,
            width,
            height,
            commands,
            arguments,
        })
    }

    pub fn arguments(&self) -> impl ExactSizeIterator<Item = f32> + '_ {
        self.arguments
            .chunks_exact(4)
            .map(|value| f32::from_le_bytes(value.try_into().unwrap()))
    }
}

impl<'a> Icon<'a> {
    pub fn variants(&self) -> impl Iterator<Item = io::Result<&'a [u8]>> {
        records(self.variants, 42)
    }
}

fn records(mut input: &[u8], tag: u64) -> impl Iterator<Item = io::Result<&[u8]>> {
    std::iter::from_fn(move || {
        if input.is_empty() {
            return None;
        }
        let record = bytes(&mut input, tag);
        if record.is_err() {
            input = &[];
        }
        Some(record)
    })
}

pub struct IconPackage<'a> {
    pub name: &'a str,
    entries: &'a [u8],
}

#[cfg(windows)]
pub struct MappedIconPackage(crate::mapped_file::View);

#[cfg(windows)]
impl MappedIconPackage {
    /// # Safety
    /// The backing file must remain immutable while this package is open.
    pub unsafe fn open(path: &std::path::Path) -> io::Result<Self> {
        let view = unsafe { crate::mapped_file::View::open(path)? };
        IconPackage::parse(view.bytes())?;
        Ok(Self(view))
    }

    pub fn package(&self) -> IconPackage<'_> {
        IconPackage::parse(self.0.bytes()).expect("validated immutable icon package header")
    }
}

impl<'a> IconPackage<'a> {
    pub fn parse(mut input: &'a [u8]) -> io::Result<Self> {
        Ok(Self {
            name: name(&mut input, 10)?,
            entries: input,
        })
    }

    pub fn icons(&self) -> impl Iterator<Item = io::Result<Icon<'a>>> {
        records(self.entries, 18).map(|entry| {
            let mut input = entry?;
            let name = name(&mut input, 10)?;
            let symbol = self::name(&mut input, 18)?;
            if integer(&mut input)? != 24 {
                return Err(invalid());
            }
            let width = integer(&mut input)?;
            if integer(&mut input)? != 32 {
                return Err(invalid());
            }
            let height = integer(&mut input)?;
            Ok(Icon {
                name,
                symbol,
                width,
                height,
                variants: input,
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_missing_contour_arguments() {
        // Opcode 8 requires two floats, but the argument field contains one.
        let record = [16, 20, 24, 20, 42, 1, 8, 50, 4, 0, 0, 0, 0];
        assert!(IconVariant::parse(&record).is_err());
    }
    #[test]
    #[ignore = "requires installed Yandex Browser 26.11.2.1267"]
    fn installed_icons() -> io::Result<()> {
        let dir = crate::installed_dir().join(r"ui_config\package");
        for (name, count) in [
            ("geometry_logos", 97),
            ("new_lgs", 7),
            ("thin_icons", 128),
            ("thin_icons_4_0", 135),
            ("white_hat", 28),
            ("win10_fat_new", 30),
        ] {
            let path = dir.join(format!("{name}.yprt"));
            #[cfg(windows)]
            let mapping = unsafe { MappedIconPackage::open(&path)? };
            #[cfg(windows)]
            let pack = mapping.package();
            #[cfg(not(windows))]
            let data = std::fs::read(path)?;
            #[cfg(not(windows))]
            let pack = IconPackage::parse(&data)?;
            assert_eq!(pack.name, name);
            let mut seen = 0;
            for icon in pack.icons() {
                let icon = icon?;
                assert!(!icon.name.is_empty() && !icon.symbol.is_empty());
                assert!(icon.width > 0 && icon.height > 0);
                assert!(icon.variants().next().is_some());
                for variant in icon.variants() {
                    let variant = IconVariant::parse(variant?)?;
                    assert!(variant.width > 0 && variant.height > 0);
                    assert!(!variant.commands.is_empty());
                    assert!(variant.arguments().all(f32::is_finite));
                }
                seen += 1;
            }
            assert_eq!(seen, count);
        }
        Ok(())
    }
}

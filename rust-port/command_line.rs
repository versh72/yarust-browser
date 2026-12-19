//! Windows browser.dll 26.11.2.1267, from 0xd05ed0 through InitFromArgv
//! (0xd061e0) and AppendSwitchesAndArguments (0x5a1b5e0).
use std::io;
use std::ops::Range;
use std::ptr::NonNull;

fn space(ch: u16) -> bool {
    matches!(ch, 9..=13 | 32 | 0x85 | 0xa0 | 0x1680 | 0x2000..=0x200a |
        0x2028 | 0x2029 | 0x202f | 0x205f | 0x3000)
}

/// RVA 0xd07400 takes a UTF-16 view and two independent direction bits.
/// Preserve unpaired surrogates and the position of an empty view.
pub fn trim_wide(mut view: &[u16], flags: u8) -> &[u16] {
    if flags & 1 != 0 {
        while let [first, rest @ ..] = view {
            if !space(*first) {
                break;
            }
            view = rest;
        }
    }
    if flags & 2 != 0 {
        while let [rest @ .., last] = view {
            if !space(*last) {
                break;
            }
            view = rest;
        }
    }
    view
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn CommandLineToArgvW(line: *const u16, count: *mut i32) -> *mut *mut u16;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LocalFree(block: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
}

/// Keep the single Windows allocation alive while its UTF-16 views are used.
/// Replaces the temporary vector of copied strings at 0xd05fbb..0xd060d2.
#[derive(Debug)]
pub struct LaunchArguments {
    block: Option<NonNull<*mut u16>>,
    count: usize,
}

impl LaunchArguments {
    /// Input excludes the terminator. The native call at 0xd05f7f passes
    /// the beginning of the trimmed view, with no length or new terminator.
    /// Therefore trailing whitespace can still be part of the last argument.
    pub fn parse(line: &[u16]) -> io::Result<Self> {
        if line.contains(&0) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "embedded NUL"));
        }
        let suffix = trim_wide(line, 1);
        if trim_wide(suffix, 2).is_empty() {
            return Ok(Self {
                block: None,
                count: 0,
            });
        }
        let mut terminated = Vec::with_capacity(suffix.len() + 1);
        terminated.extend_from_slice(suffix);
        terminated.push(0);
        let mut count = 0;
        // The input is terminated and lives through the call. On success
        // Windows allocates both pointers and strings in one local block.
        let ptr = unsafe { CommandLineToArgvW(terminated.as_ptr(), &mut count) };
        let block = NonNull::new(ptr).ok_or_else(io::Error::last_os_error)?;
        let mut args = Self {
            block: Some(block),
            count: 0,
        };
        args.count = usize::try_from(count).map_err(|_| io::ErrorKind::InvalidData)?;
        Ok(args)
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = &[u16]> + '_ {
        let pointers = match self.block {
            None => &[][..],
            // The array has count entries, all valid until LocalFree.
            Some(p) => unsafe { std::slice::from_raw_parts(p.as_ptr(), self.count) },
        };
        pointers.iter().map(|&ptr| {
            // Every argv entry is terminated, including an empty argument.
            // Returned views borrow self so the block cannot be freed early.
            unsafe {
                let mut len = 0;
                while *ptr.add(len) != 0 {
                    len += 1;
                }
                std::slice::from_raw_parts(ptr, len)
            }
        })
    }
}

impl Drop for LaunchArguments {
    fn drop(&mut self) {
        if let Some(block) = self.block.take() {
            // The block came from CommandLineToArgvW and has one owner.
            unsafe { LocalFree(block.as_ptr().cast()) };
        }
    }
}

fn ascii_lower(unit: u16) -> u16 {
    match unit {
        0x41..=0x5a => unit + 32,
        _ => unit,
    }
}

// RVA 0xb56f940 searches the trimmed raw string, skipping the executable.
// Windows has already removed its outer quotes from argv[0].
fn single_tail<'a>(raw: &'a [u16], program_len: usize, switch: &[u16]) -> Option<&'a [u16]> {
    let quotes = if raw.first() == Some(&34) { 2 } else { 0 };
    let rest = raw.get(program_len + quotes..)?;
    let start = rest.windows(switch.len()).position(|s| s == switch)?;
    rest.get(start + switch.len() + 1..)
        .filter(|s| !s.is_empty())
}

#[derive(Debug)]
struct Switch {
    start: usize,
    value: usize,
    end: usize,
}

/// Logical Windows startup parameters. Offsets refer to a single UTF-16
/// buffer so neither the caller's string nor the shell allocation is retained.
#[derive(Debug, Default)]
pub struct CommandLine {
    data: Vec<u16>,
    program_end: usize,
    switches: Vec<Switch>,
    args: Vec<Range<usize>>,
    single: bool,
}

impl CommandLine {
    pub fn parse(line: &[u16]) -> io::Result<Self> {
        let parsed = LaunchArguments::parse(line)?;
        let mut argv = parsed.iter();
        let Some(program) = argv.next() else {
            return Ok(Self::default());
        };
        let program = trim_wide(program, 3);
        let raw = trim_wide(line, 3);
        let mut result = Self {
            data: Vec::with_capacity(raw.len()),
            program_end: program.len(),
            ..Self::default()
        };
        result.data.extend_from_slice(program);
        let mut parse_switches = true;
        for token in argv {
            let token = trim_wide(token, 3);
            if parse_switches && token == [45, 45] {
                parse_switches = false;
                continue;
            }
            let prefix = match token {
                [45, 45, ..] => 2,
                [45 | 47, ..] => 1,
                _ => 0,
            };
            if !parse_switches || prefix == 0 || token.len() == prefix {
                result.append_arg(token);
                continue;
            }
            let mut parts = token.splitn(2, |&u| u == 61);
            let switch = parts.next().unwrap();
            let name = &switch[prefix..];
            // This comparison precedes the ASCII case fold at insertion.
            if name.iter().copied().eq("single-argument".encode_utf16()) {
                result.args.clear();
                if let Some(tail) = single_tail(raw, program.len(), switch) {
                    result.single = true;
                    if tail != [45, 45] {
                        result.append_arg(tail);
                    }
                }
                break;
            }
            let start = result.data.len();
            result.data.extend(name.iter().copied().map(ascii_lower));
            let value = result.data.len();
            result
                .data
                .extend_from_slice(parts.next().unwrap_or_default());
            result.switches.push(Switch {
                start,
                value,
                end: result.data.len(),
            });
        }
        Ok(result)
    }

    fn append_arg(&mut self, arg: &[u16]) {
        let start = self.data.len();
        self.data.extend_from_slice(arg);
        self.args.push(start..self.data.len());
    }

    pub fn program(&self) -> &[u16] {
        &self.data[..self.program_end]
    }

    pub fn has_single_argument_switch(&self) -> bool {
        self.single
    }

    pub fn switches(
        &self,
    ) -> impl DoubleEndedIterator<Item = (&[u16], &[u16])> + ExactSizeIterator {
        self.switches
            .iter()
            .map(|s| (&self.data[s.start..s.value], &self.data[s.value..s.end]))
    }

    /// Default duplicate handling. Names are queried without the prefix.
    pub fn switch_value(&self, name: &str) -> Option<&[u16]> {
        self.switches().rev().find_map(|(key, value)| {
            key.iter()
                .copied()
                .eq(name.encode_utf16().map(ascii_lower))
                .then_some(value)
        })
    }

    /// Like GetArgs, skip the first terminator but retain subsequent ones.
    pub fn arguments(&self) -> impl ExactSizeIterator<Item = &[u16]> {
        self.args.iter().map(|range| &self.data[range.clone()])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(s: &str) -> CommandLine {
        CommandLine::parse(&s.encode_utf16().collect::<Vec<_>>()).unwrap()
    }

    fn args(line: &CommandLine) -> Vec<String> {
        line.arguments()
            .map(|s| String::from_utf16(s).unwrap())
            .collect()
    }

    #[test]
    fn startup_names_and_values() {
        let line = parse(
            r#" "C:\Program Files\browser.exe" first /TyPe=a -TYPE="A b=c" --flag --x= "" / - -- --type=last -- "#,
        );
        assert_eq!(
            String::from_utf16(line.program()).unwrap(),
            r"C:\Program Files\browser.exe"
        );
        assert_eq!(line.switches().len(), 4);
        assert_eq!(line.switches().next().unwrap().1, [97]);
        assert_eq!(
            String::from_utf16(line.switch_value("type").unwrap()).unwrap(),
            "A b=c"
        );
        assert_eq!(line.switch_value("FLAG"), Some(&[][..]));
        assert_eq!(line.switch_value("x"), Some(&[][..]));
        assert_eq!(line.switch_value("missing"), None);
        assert_eq!(args(&line), ["first", "", "/", "-", "--type=last", "--"]);
    }

    #[test]
    fn raw_argument_preserves_quotes_and_skips_program_path() {
        let line = parse(
            r#" "C:\--single-argument x\browser.exe" old --keep=yes --single-argument  "a b" --x=y  "#,
        );
        assert!(line.has_single_argument_switch());
        assert_eq!(args(&line), [r#" "a b" --x=y"#]);
        assert_eq!(line.switches().len(), 1);
        assert!(line.switch_value("keep").is_some());
        assert_eq!(args(&parse("browser /single-argument=a b")), ["a b"]);
        assert_eq!(args(&parse("browser -single-argument a b")), ["a b"]);
        let empty = parse("browser old --single-argument");
        assert!(!empty.has_single_argument_switch());
        assert_eq!(empty.arguments().len(), 0);
        assert_eq!(
            args(&parse("b -- --single-argument a b")),
            ["--single-argument", "a", "b"]
        );
        assert_eq!(args(&parse("b --SINGLE-ARGUMENT a b")), ["a", "b"]);
    }

    #[test]
    fn wide_launch_values_and_trimmed_arguments() {
        let mut input: Vec<_> = "b \"\u{3000}пример\u{a0}\" --k=".encode_utf16().collect();
        input.push(0xd800);
        let line = CommandLine::parse(&input).unwrap();
        assert_eq!(args(&line), ["пример"]);
        assert_eq!(line.switch_value("k"), Some(&[0xd800][..]));
        assert!(parse("\t \u{2001}").program().is_empty());
        assert!(CommandLine::parse(&[0]).is_err());
    }

    #[test]
    fn native_whitespace_masks_and_directions() {
        for unit in 0..=u16::MAX {
            let yes = match unit {
                0..=32 => (0x100003e00_u64 >> unit) & 1 == 1,
                0x2028..=0x205f => (0x80000000000083_u64 >> (unit - 0x2028)) & 1 == 1,
                _ => {
                    matches!(unit, 0x85 | 0xa0 | 0x1680 | 0x3000) || unit.wrapping_sub(0x2000) < 11
                }
            };
            let data = [unit, 0xd800, unit];
            let skip = usize::from(yes);
            assert_eq!(trim_wide(&data, 0), data);
            assert_eq!(trim_wide(&data, 1), &data[skip..]);
            assert_eq!(trim_wide(&data, 2), &data[..3 - skip]);
            assert_eq!(trim_wide(&data, 3), &data[skip..3 - skip]);
        }
    }

    #[test]
    fn windows_quoting_and_empty_fields() {
        let input: Vec<u16> =
            "\u{3000} \"C:\\Яндекс Браузер\\browser.exe\" \"\" \"два слова\" abc\u{a0}"
                .encode_utf16()
                .collect();
        let args = LaunchArguments::parse(&input).unwrap();
        drop(input);
        let values: Vec<_> = args.iter().map(String::from_utf16_lossy).collect();
        assert_eq!(
            values,
            [
                "C:\\Яндекс Браузер\\browser.exe",
                "",
                "два слова",
                "abc\u{a0}"
            ]
        );
        assert_eq!(args.iter().len(), 4);
    }

    #[test]
    fn blank_input_and_unpaired_surrogate() {
        assert_eq!(LaunchArguments::parse(&[]).unwrap().iter().len(), 0);
        assert_eq!(
            LaunchArguments::parse(&[9, 32, 0x205f])
                .unwrap()
                .iter()
                .len(),
            0
        );
        assert!(LaunchArguments::parse(&[65, 0, 66]).is_err());
        let args = LaunchArguments::parse(&[65, 32, 0xd801]).unwrap();
        assert_eq!(args.iter().nth(1), Some(&[0xd801][..]));
    }
}

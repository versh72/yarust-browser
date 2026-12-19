//! Parts of ChromeMain in browser.dll 26.11.2.1267, Windows x64.
//! The table addresses identify data in the original image, never callable
//! Rust methods. The native virtual methods and content main are not ported.
use crate::command_line::CommandLine;
use crate::install_details::InstallDetailsPayload;
use crate::startup_clock::{
    creation_to_ticks, startup_microseconds, StartupProcess, StartupTimes, TimingError,
};
use std::mem::{offset_of, size_of};

/// ChromeMain saves the first two arguments separately at 0xd055be..c1.
/// The sixth argument participates in a later branch outside this block.
#[derive(Clone, Copy, Debug)]
pub struct LauncherArgs {
    pub arg1: usize,
    pub arg2: usize,
    pub arg3: i64,
    pub arg4: i64,
    pub arg5: i64,
}

/// Original offsets relative to the object at rsp+0xe0 in ChromeMain.
/// Unidentified fields retain their offsets rather than inferred types.
#[repr(C)]
pub struct MainDelegate {
    table: usize,
    words_08: [u64; 3],
    table_20: usize,
    words_28: [u64; 6],
    owned_58: Box<u64>,
    word_60: u64,
}

impl MainDelegate {
    // Constructor 0xd066e0..0xd06785. Rust owns the single heap word.
    // The compiler's static-init guard has no data initializer in this block.
    fn new(image_base: usize) -> Option<Self> {
        Some(Self {
            table: image_base.checked_add(0x10857140)?,
            words_08: [0; 3],
            table_20: image_base.checked_add(0x10b3a7b8)?,
            words_28: [0; 6],
            owned_58: Box::new(0),
            word_60: 0,
        })
    }
}

/// Parameters at rsp+0xb0 before the move to rsp+0x20 at 0xd058b9.
/// Borrowing prevents the delegate from moving while these params exist.
#[repr(C)]
pub struct MainParams<'a> {
    pub delegate: &'a MainDelegate,
    pub arg1: usize,
    pub arg2: usize,
    words_18: [usize; 2],
    flag_28: u8,
}

const _: () = {
    assert!(size_of::<MainDelegate>() == 0x68);
    assert!(offset_of!(MainDelegate, table_20) == 0x20);
    assert!(offset_of!(MainDelegate, owned_58) == 0x58);
    assert!(offset_of!(MainDelegate, word_60) == 0x60);
    assert!(size_of::<MainParams>() == 0x30);
    assert!(offset_of!(MainParams, arg1) == 8);
    assert!(offset_of!(MainParams, arg2) == 0x10);
    assert!(offset_of!(MainParams, flag_28) == 0x28);
};

#[derive(Debug, PartialEq, Eq)]
pub enum StartupError {
    AddressOverflow,
    Timing(TimingError),
    IncompatibleInstall,
}

pub struct Startup {
    delegate: MainDelegate,
    pub times: StartupTimes,
    arg1: usize,
    arg2: usize,
}

impl Startup {
    /// Initialize the recovered data and check the installation payload.
    /// Errors replace the native fatal paths. No process globals are modified.
    pub fn initialize(
        image_base: usize,
        args: LauncherArgs,
        install: &InstallDetailsPayload<'_>,
        record_creation: impl FnOnce(bool),
    ) -> Result<Self, StartupError> {
        let delegate = MainDelegate::new(image_base).ok_or(StartupError::AddressOverflow)?;
        let times = StartupTimes::capture_with(
            args.arg3,
            args.arg4,
            args.arg5,
            startup_microseconds,
            || StartupProcess::Current.creation_microseconds(),
            creation_to_ticks,
            record_creation,
        )
        .map_err(StartupError::Timing)?;
        if !install.compatible_with_main() {
            return Err(StartupError::IncompatibleInstall);
        }
        Ok(Self {
            delegate,
            times,
            arg1: args.arg1,
            arg2: args.arg2,
        })
    }

    /// Bundle the parsed Windows command line with the launch data without
    /// changing the ABI of MainParams or publishing a process-wide singleton.
    pub fn prepare(&self, raw: &[u16]) -> std::io::Result<PreparedLaunch<'_>> {
        Ok(PreparedLaunch {
            params: self.params(),
            command_line: CommandLine::parse(raw)?,
        })
    }

    pub fn params(&self) -> MainParams<'_> {
        MainParams {
            delegate: &self.delegate,
            arg1: self.arg1,
            arg2: self.arg2,
            words_18: [0; 2],
            flag_28: 0,
        }
    }
}

pub struct PreparedLaunch<'a> {
    pub params: MainParams<'a>,
    pub command_line: CommandLine,
}

/// Return mapping after the call at 0xd05906. The unsigned test on
/// (eax - 0x23) < 2 covers just 35 and 36, including on wraparound.
pub fn chrome_main_result(code: i32) -> i32 {
    match code {
        24 | 35 | 36 | 38 => 0,
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::install_details::InstallDetails;

    #[test]
    fn startup_preserves_launcher_arguments_and_image_offsets() {
        let install = InstallDetails::default();
        for base in [0x180000000, 0x7ff800000000] {
            let args = LauncherArgs {
                arg1: 0x1234,
                arg2: 0x4567,
                arg3: startup_microseconds().unwrap(),
                arg4: -10,
                arg5: i64::MAX,
            };
            let mut metric = None;
            let startup =
                Startup::initialize(base, args, install.payload(), |value| metric = Some(value))
                    .unwrap();
            assert_eq!(metric, Some(true));
            let raw = "browser.exe --type=renderer"
                .encode_utf16()
                .collect::<Vec<_>>();
            let launch = startup.prepare(&raw).unwrap();
            assert_eq!(
                String::from_utf16(launch.command_line.switch_value("type").unwrap()).unwrap(),
                "renderer"
            );
            let params = launch.params;
            let d = params.delegate;
            assert_eq!((params.arg1, params.arg2), (args.arg1, args.arg2));
            assert_eq!((params.words_18, params.flag_28), ([0; 2], 0));
            assert_eq!(
                (d.table - base, d.table_20 - base),
                (0x10857140, 0x10b3a7b8)
            );
            assert_eq!(
                (d.words_08, d.words_28, *d.owned_58, d.word_60),
                ([0; 3], [0; 6], 0, 0)
            );
            let t = &startup.times;
            assert_eq!(
                (t.launcher_arg3.get(), t.launcher_arg4, t.launcher_arg5),
                (args.arg3, args.arg4, args.arg5)
            );
            assert!(t.constructor_time >= args.arg3);
            assert_eq!(
                Some(t.process_creation_ticks),
                StartupProcess::Current.creation_ticks()
            );
        }
        assert!(MainDelegate::new(usize::MAX - 0x10857140).is_none());
    }

    #[test]
    fn missing_launcher_time_stops_before_process_query() {
        let mut sampled = false;
        let result = StartupTimes::capture_with(
            0,
            3,
            5,
            || {
                sampled = true;
                Some(10)
            },
            || unreachable!(),
            |_| unreachable!(),
            |_| unreachable!(),
        );
        assert!(sampled);
        assert_eq!(result, Err(TimingError::MissingLauncherTime));
    }

    #[test]
    fn metric_uses_raw_creation_even_when_calibration_returns_zero() {
        for raw in [0, 77] {
            let mut metric = None;
            let times = StartupTimes::capture_with(
                -1,
                0,
                0,
                || Some(9),
                || raw,
                |value| {
                    assert_eq!(value, 77);
                    Some(0)
                },
                |success| metric = Some(success),
            )
            .unwrap();
            assert_eq!(times.process_creation_ticks, 0);
            assert_eq!(metric, Some(raw != 0));
        }
    }

    #[test]
    fn maps_only_the_four_exit_codes() {
        for code in (-128_i32..=255).chain([i32::MIN, i32::MAX]) {
            let clear = (code.wrapping_sub(0x23) as u32) < 2 || code == 0x18 || code == 0x26;
            assert_eq!(chrome_main_result(code), if clear { 0 } else { code });
        }
    }
}

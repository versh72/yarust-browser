//! Rust | browser.dll | Windows x64 | Yandex 26.11.2.1267
use std::num::NonZeroI64;

/// Five consecutive startup timestamps beginning at browser.dll RVA 0x12c1fd08.
#[derive(Debug, PartialEq, Eq)]
#[repr(C)]
pub struct StartupTimes {
    pub process_creation_ticks: i64,
    pub launcher_arg3: NonZeroI64,
    pub constructor_time: i64,
    pub launcher_arg4: i64,
    pub launcher_arg5: i64,
}

impl StartupTimes {
    /// ChromeMain packages arguments 3..=5 at RVA 0xd05606. Its constructor
    /// samples the clock separately and requires argument 3 to be nonzero.
    #[cfg(windows)]
    pub fn capture(
        launcher_arg3: NonZeroI64,
        launcher_arg4: i64,
        launcher_arg5: i64,
    ) -> Option<Self> {
        Self::capture_with(
            launcher_arg3.get(),
            launcher_arg4,
            launcher_arg5,
            startup_microseconds,
            || StartupProcess::Current.creation_microseconds(),
            creation_to_ticks,
            |_| {},
        )
        .ok()
    }

    #[cfg(windows)]
    pub(crate) fn capture_with(
        arg3: i64,
        launcher_arg4: i64,
        launcher_arg5: i64,
        clock: impl FnOnce() -> Option<i64>,
        process_created: impl FnOnce() -> i64,
        convert: impl FnOnce(i64) -> Option<i64>,
        record_creation: impl FnOnce(bool),
    ) -> Result<Self, TimingError> {
        let constructor_time = clock().ok_or(TimingError::ClockUnavailable)?;
        let launcher_arg3 = NonZeroI64::new(arg3).ok_or(TimingError::MissingLauncherTime)?;
        // RVA 0xd06836 skips the store to the zero-initialized first slot
        // when GetProcessTimes fails. The other slots are still populated.
        let creation = process_created();
        let process_creation_ticks = if creation == 0 {
            0
        } else {
            convert(creation).ok_or(TimingError::CalibrationFailed)?
        };
        // 0xd06852..0xd0685f checks the raw FILETIME conversion, even if
        // the calibrated value happens to be zero.
        record_creation(creation != 0);
        Ok(Self {
            process_creation_ticks,
            launcher_arg3,
            constructor_time,
            launcher_arg4,
            launcher_arg5,
        })
    }
}

#[cfg(windows)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimingError {
    ClockUnavailable,
    MissingLauncherTime,
    CalibrationFailed,
}

const _: () = {
    assert!(std::mem::size_of::<StartupTimes>() == 40);
    assert!(std::mem::offset_of!(StartupTimes, launcher_arg3) == 8);
    assert!(std::mem::offset_of!(StartupTimes, constructor_time) == 16);
    assert!(std::mem::offset_of!(StartupTimes, launcher_arg4) == 24);
    assert!(std::mem::offset_of!(StartupTimes, launcher_arg5) == 32);
};

#[cfg(all(test, windows))]
#[test]
fn captures_constructor_time_between_launcher_values() {
    let start = NonZeroI64::new(startup_microseconds().unwrap()).unwrap();
    let record = StartupTimes::capture(start, 0, i64::MIN).unwrap();
    assert_eq!(
        Some(record.process_creation_ticks),
        StartupProcess::Current.creation_ticks()
    );
    assert_eq!(
        (
            record.launcher_arg3,
            record.launcher_arg4,
            record.launcher_arg5
        ),
        (start, 0, i64::MIN)
    );
    assert!((start.get()..=startup_microseconds().unwrap()).contains(&record.constructor_time));
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcess() -> *mut std::ffi::c_void;
    fn GetSystemTimePreciseAsFileTime(time: *mut i64);
    fn GetProcessTimes(
        process: *mut std::ffi::c_void,
        creation: *mut i64,
        exit: *mut i64,
        kernel: *mut i64,
        user: *mut i64,
    ) -> i32;
    fn QueryPerformanceCounter(value: *mut i64) -> i32;
    fn QueryPerformanceFrequency(value: *mut i64) -> i32;
}

/// Process selector used by the creation-time routine at DLL RVA 0xd0691d.
#[cfg(windows)]
pub enum StartupProcess<'a> {
    Current,
    Handle(std::os::windows::io::BorrowedHandle<'a>),
}

#[cfg(windows)]
impl StartupProcess<'_> {
    /// Process creation on the ChromeMain performance-counter timeline.
    pub fn creation_ticks(&self) -> Option<i64> {
        let creation = self.creation_microseconds();
        if creation == 0 {
            return None;
        }
        creation_to_ticks(creation)
    }

    pub fn creation_microseconds(&self) -> i64 {
        let process = match self {
            Self::Handle(handle) => *handle,
            // Windows keeps this pseudo-handle valid for the process lifetime.
            Self::Current => unsafe {
                std::os::windows::io::BorrowedHandle::borrow_raw(GetCurrentProcess())
            },
        };
        process_creation_microseconds(process)
    }
}

#[cfg(windows)]
pub(crate) fn creation_to_ticks(creation: i64) -> Option<i64> {
    let (wall, ticks) = startup_clock_reference()?;
    calibrated_ticks(creation, wall, ticks)
}

#[cfg(windows)]
fn startup_clock_reference() -> Option<(i64, i64)> {
    static REFERENCE: std::sync::OnceLock<(i64, i64)> = std::sync::OnceLock::new();
    if let Some(reference) = REFERENCE.get() {
        return Some(*reference);
    }
    // The DLL samples QPC before FILETIME at RVA 0x1e84150. It refreshes
    // that pair if the elapsed sample at RVA 0xd06b31 exceeds 60 seconds.
    let wall_reference = loop {
        let start = startup_microseconds()?;
        let mut filetime = 0;
        unsafe { GetSystemTimePreciseAsFileTime(&mut filetime) };
        let elapsed = startup_microseconds()?.saturating_sub(start);
        if elapsed <= 60_000_000 {
            break (filetime / 10).saturating_add(elapsed);
        }
    };
    let ticks_reference = startup_microseconds()?;
    Some(*REFERENCE.get_or_init(|| (wall_reference, ticks_reference)))
}

/// Creation time in microseconds since the Windows epoch (DLL RVA 0xd068f0).
#[cfg(windows)]
pub fn process_creation_microseconds(process: std::os::windows::io::BorrowedHandle<'_>) -> i64 {
    use std::os::windows::io::AsRawHandle;
    let [mut creation, mut exit, mut kernel, mut user] = [0i64; 4];
    // Each aligned slot can hold the eight bytes of one Win32 FILETIME.
    let ok = unsafe {
        GetProcessTimes(
            process.as_raw_handle(),
            &mut creation,
            &mut exit,
            &mut kernel,
            &mut user,
        )
    };
    match (ok, creation) {
        (0, _) => 0,
        (_, -1) => i64::MAX,
        (_, ticks) => ticks / 10,
    }
}

#[cfg(all(test, windows))]
#[test]
fn current_process_creation_is_stable() {
    use std::os::windows::io::AsHandle;
    let first = StartupProcess::Current.creation_microseconds();
    assert!(first > 0 && first < i64::MAX);
    let mut child = std::process::Command::new("cmd.exe")
        .args(["/d", "/c", "exit", "0"])
        .spawn()
        .unwrap();
    assert!(child.wait().unwrap().success());
    let child_time = StartupProcess::Handle(child.as_handle()).creation_microseconds();
    assert!(child_time >= first && child_time < i64::MAX);
    assert_eq!(StartupProcess::Current.creation_microseconds(), first);
    let ticks = StartupProcess::Current.creation_ticks().unwrap();
    assert_eq!(Some(ticks), StartupProcess::Current.creation_ticks());
    let child_ticks = StartupProcess::Handle(child.as_handle())
        .creation_ticks()
        .unwrap();
    assert_eq!(child_ticks - ticks, child_time - first);
    assert!(ticks <= startup_microseconds().unwrap());
}

/// Microseconds on the Windows performance-counter timeline used during startup.
#[cfg(windows)]
pub fn startup_microseconds() -> Option<i64> {
    static FREQUENCY: std::sync::OnceLock<Option<NonZeroI64>> = std::sync::OnceLock::new();
    let frequency = (*FREQUENCY.get_or_init(|| {
        let mut value = 0;
        // Both Win32 calls write one aligned LARGE_INTEGER to caller-owned storage.
        let ok = unsafe { QueryPerformanceFrequency(&mut value) };
        NonZeroI64::new(value).filter(|_| ok != 0 && value > 0)
    }))?;
    let mut counter = 0;
    let ok = unsafe { QueryPerformanceCounter(&mut counter) };
    (ok != 0).then(|| ticks_to_microseconds(counter, frequency))
}

#[cfg(all(test, windows))]
#[test]
fn live_startup_clock_advances() {
    let before = startup_microseconds().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));
    assert!(startup_microseconds().unwrap() > before);
}

/// Converts startup counter ticks using the two paths at RVAs 0xd067bd and 0xd068be.
pub fn ticks_to_microseconds(ticks: i64, frequency: NonZeroI64) -> i64 {
    let frequency = frequency.get();
    const SCALE: i64 = 1_000_000;
    if ticks <= i64::MAX / SCALE {
        return ticks.wrapping_mul(SCALE) / frequency;
    }
    let seconds = ticks / frequency;
    let remainder = ticks % frequency;
    seconds
        .wrapping_mul(SCALE)
        .wrapping_add(remainder.wrapping_mul(SCALE) / frequency)
}

#[test]
fn startup_counter_conversion() {
    let frequency = NonZeroI64::new(10_000_000).unwrap();
    let boundary = i64::MAX / 1_000_000;
    for ticks in [0, 9, 10, boundary, boundary + 1, i64::MAX] {
        assert_eq!(ticks_to_microseconds(ticks, frequency), ticks / 10);
    }
}

/// Maps a wall-clock timestamp to the performance-counter timeline using the
/// two calibration values read at DLL RVAs 0xd06c10 and 0xd06c2c.
/// None represents the native fatal branch for equal infinite operands.
pub fn calibrated_ticks(wall: i64, wall_reference: i64, ticks_reference: i64) -> Option<i64> {
    let elapsed = wall_reference.saturating_sub(wall);
    match elapsed {
        i64::MIN | i64::MAX if elapsed == ticks_reference => None,
        i64::MIN => Some(i64::MAX),
        i64::MAX => Some(i64::MIN),
        delta => Some(ticks_reference.saturating_sub(delta)),
    }
}

#[test]
fn calibrated_clock_preserves_offsets_and_limits() {
    assert_eq!(calibrated_ticks(85, 100, 50), Some(35));
    assert_eq!(calibrated_ticks(115, 100, 50), Some(65));
    assert_eq!(calibrated_ticks(i64::MIN, 1, 0), Some(i64::MIN));
    assert_eq!(calibrated_ticks(i64::MAX, -2, 0), Some(i64::MAX));
    assert_eq!(calibrated_ticks(0, i64::MAX, i64::MAX), None);
    assert_eq!(calibrated_ticks(0, i64::MIN, i64::MIN), None);
}

//! Rust | browser.exe and browser.dll | Windows x64 | Yandex 26.11.2.1267
//! Build identity (SHA-256):
//! EXE 9DCB762FF9CA56A83505381634A95FFB47E1CBD05BD89E5E2553A3D334B50C28
//! DLL DB36BA6EC2A6FD48E5ABBB5E26972BE511A0A493995E128DAF256091592D458F

use std::ffi::CStr;
#[cfg(all(windows, target_arch = "x86_64"))]
pub mod command_line;
pub mod dbdata;
pub mod icons;
pub mod media_preload;
pub mod icu;
#[cfg(target_pointer_width = "64")]
pub mod install_details;
#[cfg(target_pointer_width = "64")]
pub mod install_descriptor;
#[cfg(all(windows, target_arch = "x86_64"))]
pub mod main_delegate;
#[cfg(windows)]
mod mapped_file;
pub mod pak;
pub mod snapshot;
pub mod startup_clock;
pub mod v8_date;
pub mod v8_generator;
pub mod v8_ignition;
pub mod version_page;
pub mod webui_document;

#[cfg(test)]
fn installed_dir() -> std::path::PathBuf {
    std::env::var_os("YANDEX_COMPAT_DIR").map(Into::into).unwrap_or_else(||
        r"C:\Program Files\Yandex\YandexBrowser\Application\26.11.2.1267".into())
}

#[cfg(all(windows, target_arch = "x86_64"))]
pub mod verifier_trace;

/// browser.exe RVA 0x11aef0. The native bindings supply the global at
/// RVA 0x541758, lookup in GetModuleHandleW(NULL), a guarded indirect call,
/// and the initializer at RVA 0xab680, respectively.
pub fn get_handle_verifier(
    read_global: impl Fn() -> usize,
    lookup_in_executable: impl FnOnce(&CStr) -> usize,
    own_address: usize,
    invoke: impl FnOnce(usize) -> usize,
    initialize: impl FnOnce(usize, bool),
) -> usize {
    if read_global() == 0 {
        let address = lookup_in_executable(c"GetHandleVerifier");
        let is_local = address != 0 && address == own_address;
        let verifier = if address != 0 && !is_local {
            invoke(address)
        } else {
            0
        };
        initialize(verifier, is_local);
    }
    read_global()
}

#[test]
fn verifier_export_resolution() {
    use std::cell::Cell;
    for (cached, address, expected_calls) in [
        (0, 0, (1, 0, 1)), (0, 10, (1, 0, 1)),
        (0, 20, (1, 1, 1)), (99, 20, (0, 0, 0)),
    ] {
        let global = Cell::new(cached);
        let (mut lookups, mut calls, mut initializations) = (0, 0, 0);
        let result = get_handle_verifier(
            || global.get(),
            |name| { assert_eq!(name, c"GetHandleVerifier"); lookups += 1; address },
            10,
            |target| { assert_eq!(target, 20); calls += 1; 42 },
            |value, local| {
                assert_eq!(value, if address == 20 { 42 } else { 0 });
                assert_eq!(local, address == 10);
                initializations += 1;
                global.set(55);
            },
        );
        assert_eq!(result, if cached == 0 { 55 } else { cached });
        assert_eq!((lookups, calls, initializations), expected_calls);
    }
}

/// IsSandboxedProcess, EXE RVA 0x1d4ef0 and DLL RVA 0x3cfe730.
/// Both bodies compare one module-local qword to zero, then SETNE AL; RET.
/// The caller supplies the observed word. Its initialization is outside this body.
pub fn is_sandboxed_process(state_word: u64) -> bool {
    state_word != 0
}

/// Shared registration order and error propagation of sqlite3_dbdata_init.
/// EXE RVA 0x47d600 calls a specialized three-argument helper.
/// DLL RVA 0xb7c4f30 also passes a shared descriptor and a null fifth argument.
/// The callback binds those build-specific arguments and the database handle.
pub fn sqlite3_dbdata_init(mut register: impl FnMut(&CStr, usize) -> i32) -> i32 {
    let status = register(c"sqlite_dbdata", 0);
    if status != 0 {
        return status;
    }
    register(c"sqlite_dbptr", 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_the_full_word() {
        assert!(!is_sandboxed_process(0));
        for bit in 0..64 {
            assert!(is_sandboxed_process(1 << bit));
        }
    }

    #[test]
    fn first_failure_stops_registration() {
        let mut calls = 0;
        let status = sqlite3_dbdata_init(|name, mode| {
            assert_eq!((name, mode), (c"sqlite_dbdata", 0));
            calls += 1;
            -17
        });
        assert_eq!((calls, status), (1, -17));
    }

    #[test]
    fn second_registration_determines_result() {
        for last_status in [0, 7, -3] {
            let mut calls = Vec::new();
            let actual = sqlite3_dbdata_init(|name, mode| {
                calls.push((name.to_owned(), mode));
                if calls.len() == 1 { 0 } else { last_status }
            });
            assert_eq!(calls, [(c"sqlite_dbdata".to_owned(), 0), (c"sqlite_dbptr".to_owned(), 1)]);
            assert_eq!(actual, last_status);
        }
    }
}

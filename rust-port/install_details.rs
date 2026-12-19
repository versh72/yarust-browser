//! Rust | browser_elf.dll | Windows x64 | Yandex 26.11.2.1267
use crate::install_descriptor::{InstallDescriptor, DEFAULT_DESCRIPTOR};
use std::ffi::{c_char, c_void};
pub(crate) const BROWSER_VERSION: &std::ffi::CStr = c"26.11.2.1267";
const CHROMIUM_VERSION: &[u8; 16] = b"154.0.8037.1267\0";

/// Default payload built at RVA 0xfd22a and returned by GetInstallDetailsPayload.
/// The descriptor is borrowed so its address remains valid throughout use.
#[repr(C)]
pub struct InstallDetailsPayload<'a> {
    size: usize,
    chromium_version: &'static [u8; 16],
    browser_version: *const c_char,
    descriptor: &'a InstallDescriptor,
    storage_a: *const u8,
    state: [usize; 3],
    storage_b: *const u8,
    storage_c: *const u8,
    trailing: usize,
}

impl<'a> InstallDetailsPayload<'a> {
    fn new(descriptor: &'a InstallDescriptor) -> Self {
        Self {
            size: std::mem::size_of::<Self>(),
            chromium_version: CHROMIUM_VERSION,
            browser_version: BROWSER_VERSION.as_ptr(),
            descriptor,
            storage_a: std::ptr::null(),
            state: [0; 3],
            storage_b: std::ptr::null(),
            storage_c: std::ptr::null(),
            trailing: 0,
        }
    }

    pub fn as_ptr(&self) -> *const c_void {
        std::ptr::from_ref(self).cast()
    }

    /// ChromeMain, DLL RVAs 0xd05774..0xd057c6. Only the compatibility
    /// decision is ported. The diagnostic reporter is outside this block.
    /// The version bytes come from the recovered browser_elf payload.
    pub fn compatible_with_main(&self) -> bool {
        self.size == 0x58
            && self.chromium_version == CHROMIUM_VERSION
            && self.descriptor.declared_size() == 0x108
    }
}

const _: () = {
    assert!(std::mem::size_of::<InstallDetailsPayload>() == 0x58);
    assert!(std::mem::offset_of!(InstallDetailsPayload, chromium_version) == 8);
    assert!(std::mem::offset_of!(InstallDetailsPayload, descriptor) == 0x18);
};

/// Owns the backing storage referenced by the initialized default payload.
#[repr(C)]
struct InstallDetailsStorage {
    backing: [u8; 96],
    payload: InstallDetailsPayload<'static>,
}

#[test]
fn main_checks_the_engine_version_and_payload_layout() {
    let mut details = InstallDetails::default();
    assert!(details.payload().compatible_with_main());
    details.0.payload.chromium_version = b"154.0.8037.1268\0";
    assert!(!details.payload().compatible_with_main());
    details.0.payload.chromium_version = CHROMIUM_VERSION;
    details.0.payload.size -= 1;
    assert!(!details.payload().compatible_with_main());
}

pub struct InstallDetails(Box<InstallDetailsStorage>);

impl Default for InstallDetails {
    fn default() -> Self {
        let mut storage = Box::new(InstallDetailsStorage {
            backing: [0; 96],
            payload: InstallDetailsPayload::new(&DEFAULT_DESCRIPTOR),
        });
        let base = storage.backing.as_ptr();
        storage.payload.storage_a = base;
        storage.payload.storage_b = base.wrapping_add(48);
        storage.payload.storage_c = base.wrapping_add(72);
        Self(storage)
    }
}

impl InstallDetails {
    pub fn payload(&self) -> &InstallDetailsPayload<'static> {
        &self.0.payload
    }
}

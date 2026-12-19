//! Rust | browser_elf.dll | Windows x64 | Yandex 26.11.2.1267
use std::ffi::c_void;

#[repr(C)]
pub struct InstallDescriptor {
    header: [u64; 2],
    names: [*const c_void; 12],
    identifiers: [u64; 12],
    identifier: *const c_void,
    mode: u64,
    channel: *const c_void,
    options: [u64; 3],
    sid: *const c_void,
}
// All pointer fields reference immutable static data.
unsafe impl Sync for InstallDescriptor {}
const _: () = assert!(size_of::<InstallDescriptor>() == 0x108);

impl InstallDescriptor {
    pub(crate) fn declared_size(&self) -> u64 {
        self.header[0]
    }
}

static EMPTY_PREFIX: [u16; 1] = [0];
static EMPTY_SUFFIX: [u16; 1] = [0];
static EMPTY_CHANNEL: [u16; 1] = [0];
static YANDEX: [u16; 7] = [89, 97, 110, 100, 101, 120, 0];
static HTML_CLASS: [u16; 11] = [89, 97, 110, 100, 101, 120, 72, 84, 77, 76, 0];
static HTML_DESCRIPTION: [u16; 21] = [
    89, 97, 110, 100, 101, 120, 32, 72, 84, 77, 76, 32, 68, 111, 99, 117, 109, 101, 110, 116, 0,
];
static PDF_CLASS: [u16; 10] = [89, 97, 110, 100, 101, 120, 80, 68, 70, 0];
static PDF_DESCRIPTION: [u16; 20] = [
    89, 97, 110, 100, 101, 120, 32, 80, 68, 70, 32, 68, 111, 99, 117, 109, 101, 110, 116, 0,
];
static APP_GUID: [u16; 39] = [
    123, 55, 68, 50, 66, 51, 69, 49, 68, 45, 68, 48, 57, 54, 45, 52, 53, 57, 52, 45, 57, 68, 56,
    70, 45, 65, 54, 54, 54, 55, 70, 49, 50, 69, 48, 65, 67, 125, 0,
];
static IDENTIFIER: [u16; 8] = [22538, 41981, 65492, 16501, 29841, 53365, 39345, 52179];
static APP_SID: [u16; 74] = [
    83, 45, 49, 45, 49, 53, 45, 50, 45, 53, 57, 52, 49, 52, 50, 49, 53, 50, 56, 45, 53, 52, 57, 57,
    53, 54, 57, 49, 54, 54, 45, 57, 53, 51, 55, 57, 52, 53, 50, 52, 51, 45, 51, 53, 50, 52, 51, 51,
    54, 49, 56, 45, 52, 57, 49, 53, 52, 49, 52, 54, 53, 50, 45, 51, 55, 53, 55, 53, 55, 50, 52, 48,
    45, 0,
];

/// Default install mode at browser_elf.dll RVA 0x3fd560.
pub static DEFAULT_DESCRIPTOR: InstallDescriptor = InstallDescriptor {
    header: [0x108, 0x0],
    names: [
        EMPTY_PREFIX.as_ptr().cast(),
        EMPTY_SUFFIX.as_ptr().cast(),
        EMPTY_CHANNEL.as_ptr().cast(),
        EMPTY_CHANNEL.as_ptr().cast(),
        YANDEX.as_ptr().cast(),
        YANDEX.as_ptr().cast(),
        HTML_CLASS.as_ptr().cast(),
        HTML_DESCRIPTION.as_ptr().cast(),
        EMPTY_PREFIX.as_ptr().cast(),
        PDF_CLASS.as_ptr().cast(),
        PDF_DESCRIPTION.as_ptr().cast(),
        APP_GUID.as_ptr().cast(),
    ],
    identifiers: [
        0x4ec908d6635efa6f,
        0x595197de0f8a14bd,
        0x4d6b6db4d133b120,
        0xb0b1a18cbf83fe8b,
        0x496600c6bb19a0e5,
        0x3ad9fec6fe5ab294,
        0x0,
        0x0,
        0x447f442d83f69367,
        0xf29cbe973f0ecc8b,
        0x4d837682e0b03e2d,
        0x572af7445ffb9,
    ],
    identifier: IDENTIFIER.as_ptr().cast(),
    mode: 1,
    channel: EMPTY_CHANNEL.as_ptr().cast(),
    options: [0x10100000001, 0x6500000000, 0x700000006c],
    sid: APP_SID.as_ptr().cast(),
};

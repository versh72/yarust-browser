// Rust | browser.dll | Windows x64 | Yandex 26.11.2.1267
use std::ffi::c_void;
use std::fs::File;
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr::{self, NonNull};

#[link(name = "kernel32")]
extern "system" {
    fn CreateFileMappingW(file: *mut c_void, attrs: *const c_void, protect: u32,
        high: u32, low: u32, name: *const u16) -> *mut c_void;
    fn MapViewOfFile(mapping: *mut c_void, access: u32, high: u32,
        low: u32, length: usize) -> *mut c_void;
    fn UnmapViewOfFile(address: *const c_void) -> i32;
}

pub(crate) struct View {
    base: NonNull<u8>,
    length: usize,
    _file: File,
}

// Windows file views have process-wide addresses and can be unmapped on any
// thread. The owner exposes only shared slices and open requires immutable
// backing storage for their entire lifetime.
unsafe impl Send for View {}
unsafe impl Sync for View {}

impl Drop for View {
    fn drop(&mut self) {
        unsafe { UnmapViewOfFile(self.base.as_ptr().cast()); }
    }
}

impl View {
    pub(crate) fn bytes(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.base.as_ptr(), self.length) }
    }
}

impl View {
    /// The file contents must remain immutable for the lifetime of the mapping.
    pub(crate) unsafe fn open(path: &Path) -> io::Result<Self> {
        let file = File::options().read(true).share_mode(1).open(path)?;
        let length = usize::try_from(file.metadata()?.len()).map_err(|_| io::Error::from(io::ErrorKind::InvalidData))?;
        if !(1..=isize::MAX as usize).contains(&length) {
            return Err(io::Error::from(io::ErrorKind::InvalidData));
        }
        let raw = CreateFileMappingW(file.as_raw_handle(), ptr::null(), 2, 0, 0, ptr::null());
        if raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        let mapping = OwnedHandle::from_raw_handle(raw);
        let base = NonNull::new(MapViewOfFile(mapping.as_raw_handle(), 4, 0, 0, length).cast())
            .ok_or_else(io::Error::last_os_error)?;
        Ok(Self { base, length, _file: file })
    }
}

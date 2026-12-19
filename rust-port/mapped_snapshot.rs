// Rust | browser.dll | Windows x64 | Yandex 26.11.2.1267, V8 15.4.80.20
use super::{invalid, ReadOnlyHeap, Snapshot};
use crate::mapped_file::View;
use std::{io, ops::Range, path::Path};

pub struct MappedSnapshot {
    view: View,
    payloads: [Range<usize>; 6],
}

impl MappedSnapshot {
    /// Opens a read-only view and validates the snapshot before exposing sections.
    ///
    /// # Safety
    /// The backing bytes must stay immutable while the snapshot is open,
    /// including through any previously created writable file mappings.
    pub unsafe fn open(path: &Path) -> io::Result<Self> {
        let view = View::open(path)?;
        let payloads = Snapshot::parse(view.bytes())?.payloads;
        Ok(Self { view, payloads })
    }

    pub fn section(&self, index: usize) -> Option<&[u8]> {
        self.payloads
            .get(index)
            .map(|range| &self.view.bytes()[range.clone()])
    }

    pub fn read_only_heap(&self) -> io::Result<ReadOnlyHeap<'_>> {
        ReadOnlyHeap::parse(self.section(0).ok_or_else(invalid)?)
    }
}

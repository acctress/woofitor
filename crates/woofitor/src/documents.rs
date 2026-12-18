use gpui::SharedString;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use woofitor_core::{Buffer, Edit};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DocumentId(u64);

impl DocumentId {
    pub fn next() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

pub struct PathChanged;

#[derive(Clone)]
pub enum DocumentEvent {
    Opened {
        id: DocumentId,
        path: Option<PathBuf>,
        language: Option<SharedString>,
        text: Buffer,
        revision: u64,
    },
    Changed {
        id: DocumentId,
        revision: u64,
        inverse: Edit,
        text: Buffer,
    },
    Saved {
        id: DocumentId,
    },
    Closed {
        id: DocumentId,
    },
}

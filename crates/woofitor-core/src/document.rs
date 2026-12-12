use std::fmt;
use std::fmt::Formatter;
use std::io::Write;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::history::History;
use crate::{Buffer, Edit, EditError};

const BOM: &[u8] = b"\xEF\xBB\xBF";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum LineEnding {
    #[default]
    LF,
    CRLF,
}

impl LineEnding {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::LF => "\n",
            Self::CRLF => "\r\n",
        }
    }

    pub fn detect(text: &str) -> Self {
        match text.find('\n') {
            Some(i) if text[..i].ends_with('\r') => Self::CRLF,
            Some(_) => Self::LF,
            None => Self::platform(),
        }
    }

    pub fn normalize(self, text: &str) -> String {
        let lf = text.replace("\r\n", "\n").replace('\r', "\n");
        match self {
            Self::LF => lf,
            Self::CRLF => lf.replace('\n', "\r\n"),
        }
    }

    pub fn platform() -> Self {
        if cfg!(windows) { Self::CRLF } else { Self::LF }
    }
}

#[derive(Debug)]
pub enum DocumentError {
    Io(std::io::Error),
    NotUtf8,
}

impl fmt::Display for DocumentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => write!(f, "{err}"),
            Self::NotUtf8 => write!(f, "file is not valid UTF-8"),
        }
    }
}

impl std::error::Error for DocumentError {}

impl From<std::io::Error> for DocumentError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err)
    }
}

pub struct Snapshot {
    buffer: Buffer,
    bom: bool,
    state: u64,
}

pub struct Saved {
    path: PathBuf,
    state: u64,
}

impl Snapshot {
    pub fn write(self, path: impl Into<PathBuf>) -> Result<Saved, DocumentError> {
        static NEXT_TMP: AtomicU64 = AtomicU64::new(0);

        let path = path.into();
        let mut tmp = path.clone().into_os_string();
        tmp.push(format!(
            ".woofitor-tmp-{}-{}",
            std::process::id(),
            NEXT_TMP.fetch_add(1, Ordering::Relaxed)
        ));
        let tmp = PathBuf::from(tmp);

        let written = self
            .write_file(&tmp)
            .and_then(|()| std::fs::rename(&tmp, &path));
        if let Err(err) = written {
            let _ = std::fs::remove_file(&tmp);
            return Err(err.into());
        }

        Ok(Saved {
            path,
            state: self.state,
        })
    }

    fn write_file(&self, path: &Path) -> std::io::Result<()> {
        let mut out = std::io::BufWriter::new(std::fs::File::create(path)?);
        if self.bom {
            out.write_all(BOM)?;
        }
        self.buffer.write_to(&mut out)?;
        out.into_inner().map_err(|e| e.into_error())?.sync_all()
    }
}

pub struct Document {
    buffer: Buffer,
    history: History,
    path: Option<PathBuf>,
    line_ending: LineEnding,
    bom: bool,
}

impl Default for Document {
    fn default() -> Self {
        Self::new()
    }
}

impl Document {
    pub fn new() -> Self {
        Self {
            buffer: Buffer::new(""),
            history: History::default(),
            path: None,
            line_ending: LineEnding::platform(),
            bom: false,
        }
    }

    pub fn with_path(path: impl Into<PathBuf>) -> Self {
        Self {
            path: Some(path.into()),
            ..Self::new()
        }
    }

    pub fn open(path: impl AsRef<Path>) -> Result<Self, DocumentError> {
        let path = path.as_ref();
        let bytes = std::fs::read(path)?;
        let (bom, body) = match bytes.strip_prefix(BOM) {
            Some(rest) => (true, rest),
            None => (false, &bytes[..]),
        };

        let text = std::str::from_utf8(body).map_err(|_| DocumentError::NotUtf8)?;

        Ok(Self {
            buffer: Buffer::new(text),
            history: History::default(),
            path: Some(path.to_path_buf()),
            line_ending: LineEnding::detect(text),
            bom,
        })
    }

    pub fn snapshot(&mut self) -> Snapshot {
        Snapshot {
            buffer: self.buffer.clone(),
            bom: self.bom,
            state: self.history.checkpoint(),
        }
    }

    pub fn finish_save(&mut self, saved: Saved) {
        self.path = Some(saved.path);
        self.history.mark_saved(saved.state);
    }

    pub fn apply(&mut self, edit: Edit) -> Result<(), EditError> {
        self.history.apply(&mut self.buffer, edit)
    }

    pub fn undo(&mut self) -> Result<Option<Range<usize>>, EditError> {
        self.history.undo(&mut self.buffer)
    }

    pub fn redo(&mut self) -> Result<Option<Range<usize>>, EditError> {
        self.history.redo(&mut self.buffer)
    }

    pub fn break_group(&mut self) {
        self.history.break_group();
    }

    pub fn buffer(&self) -> &Buffer {
        &self.buffer
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn name(&self) -> String {
        self.path
            .as_deref()
            .and_then(Path::file_name)
            .map_or_else(|| "untitled".into(), |n| n.to_string_lossy().into_owned())
    }

    pub fn line_ending(&self) -> LineEnding {
        self.line_ending
    }

    pub fn version(&self) -> u64 {
        self.history.state()
    }

    pub fn is_dirty(&self) -> bool {
        !self.history.is_saved()
    }
}

impl std::fmt::Display for LineEnding {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            LineEnding::LF => write!(f, "LF"),
            LineEnding::CRLF => write!(f, "CRLF"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("woofitor-test-{}-{name}", std::process::id()))
    }

    fn temp_file(name: &str, bytes: &[u8]) -> PathBuf {
        let path = temp_path(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    fn insert(at: usize, text: &str) -> Edit {
        Edit {
            start: at,
            end: at,
            text: text.into(),
        }
    }

    fn save(doc: &mut Document, path: &Path) {
        let saved = doc.snapshot().write(path).unwrap();
        doc.finish_save(saved);
    }

    #[test]
    fn detects_line_endings() {
        assert_eq!(LineEnding::detect("a\nb"), LineEnding::LF);
        assert_eq!(LineEnding::detect("a\r\nb"), LineEnding::CRLF);
        assert_eq!(LineEnding::detect("abc"), LineEnding::platform());
    }

    #[test]
    fn bom_and_crlf_round_trip_byte_for_byte() {
        let path = temp_file("bom-crlf.txt", b"\xEF\xBB\xBFone\r\ntwo\r\n");
        let mut doc = Document::open(&path).unwrap();
        assert_eq!(doc.line_ending(), LineEnding::CRLF);
        assert_eq!(doc.buffer().to_string(), "one\r\ntwo\r\n");

        doc.apply(insert(3, "!")).unwrap();
        assert!(doc.is_dirty());
        save(&mut doc, &path);
        assert!(!doc.is_dirty());

        assert_eq!(
            std::fs::read(&path).unwrap(),
            b"\xEF\xBB\xBFone!\r\ntwo\r\n"
        );
        let tmp_prefix = format!(
            "{}.woofitor-tmp",
            path.file_name().unwrap().to_string_lossy()
        );
        let leftover = std::fs::read_dir(std::env::temp_dir())
            .unwrap()
            .filter_map(Result::ok)
            .any(|e| e.file_name().to_string_lossy().starts_with(&tmp_prefix));
        assert!(!leftover, "temporary file left behind");
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn rejects_invalid_utf8() {
        let path = temp_file("bad.txt", b"\xff\xfe");
        assert!(matches!(Document::open(&path), Err(DocumentError::NotUtf8)));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn untitled_document_gets_path_on_save() {
        let path = temp_path("untitled.txt");
        let mut doc = Document::new();
        assert_eq!(doc.name(), "untitled");
        doc.apply(insert(0, "hi")).unwrap();
        save(&mut doc, &path);

        assert!(!doc.is_dirty());
        assert_eq!(doc.path(), Some(path.as_path()));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "hi");
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn edits_during_a_save_stay_dirty() {
        let path = temp_path("during.txt");
        let mut doc = Document::new();
        doc.apply(insert(0, "a")).unwrap();

        let snapshot = doc.snapshot();
        doc.apply(insert(1, "b")).unwrap();
        doc.finish_save(snapshot.write(&path).unwrap());

        assert!(doc.is_dirty());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "a");
        doc.undo().unwrap();
        assert!(!doc.is_dirty());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn failed_write_keeps_document_dirty_and_untitled() {
        let mut doc = Document::new();
        doc.apply(insert(0, "hi")).unwrap();
        let missing_dir = temp_path("no-such-dir").join("file.txt");

        assert!(matches!(
            doc.snapshot().write(&missing_dir),
            Err(DocumentError::Io(_))
        ));
        assert!(doc.is_dirty());
        assert_eq!(doc.path(), None);
    }

    #[test]
    fn normalize_converts_every_break_style() {
        let mixed = "a\r\nb\nc\rd";
        assert_eq!(LineEnding::LF.normalize(mixed), "a\nb\nc\nd");
        assert_eq!(LineEnding::CRLF.normalize(mixed), "a\r\nb\r\nc\r\nd");
        assert_eq!(LineEnding::CRLF.normalize("no breaks"), "no breaks");
    }
}

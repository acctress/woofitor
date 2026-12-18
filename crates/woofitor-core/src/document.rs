use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::fmt::Formatter;
use std::io::Write;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::diagnostics::{shift, shift_range};
use crate::history::History;
use crate::syntax::{ParseJob, Parsed, Syntax};

pub const MAX_PENDING_REVISIONS: u64 = 256;
use crate::{Buffer, Diagnostic, Diagnostics, Edit, EditError, ProviderId};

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

    pub fn toggled(self) -> Self {
        match self {
            Self::LF => Self::CRLF,
            Self::CRLF => Self::LF,
        }
    }

    fn of_first_line(buffer: &Buffer) -> Option<Self> {
        if buffer.len_lines() < 2 {
            return None;
        }
        let end = buffer.line_range_at(0).end;
        if buffer.text(end - 1..end) != "\n" {
            return None;
        }
        let crlf = end >= 2 && buffer.is_boundary(end - 2) && buffer.text(end - 2..end - 1) == "\r";
        Some(if crlf { Self::CRLF } else { Self::LF })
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
    edits: u64,
    syntax: Option<Syntax>,
    diagnostics: Diagnostics,
    changes: Vec<(u64, Edit, Buffer)>,
    log: VecDeque<(u64, Edit)>,
    log_base: u64,
    pins: BTreeMap<ProviderId, u64>,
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
            edits: 0,
            syntax: None,
            diagnostics: Diagnostics::default(),
            changes: Vec::new(),
            log: VecDeque::new(),
            log_base: 0,
            pins: BTreeMap::new(),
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
            edits: 0,
            syntax: None,
            diagnostics: Diagnostics::default(),
            changes: Vec::new(),
            log: VecDeque::new(),
            log_base: 0,
            pins: BTreeMap::new(),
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
        let inverse = self.history.apply(&mut self.buffer, edit)?;
        self.changed(&inverse, self.buffer.clone());
        Ok(())
    }

    pub fn apply_group(&mut self, edits: Vec<Edit>) -> Result<(), EditError> {
        let steps = self.history.apply_group(&mut self.buffer, edits)?;
        self.replayed(steps);
        Ok(())
    }

    pub fn undo(&mut self) -> Result<Option<Range<usize>>, EditError> {
        let Some(steps) = self.history.undo(&mut self.buffer)? else {
            return Ok(None);
        };
        let range = self.replayed(steps);
        self.sync_line_ending();
        Ok(range)
    }

    pub fn redo(&mut self) -> Result<Option<Range<usize>>, EditError> {
        let Some(steps) = self.history.redo(&mut self.buffer)? else {
            return Ok(None);
        };
        let range = self.replayed(steps);
        self.sync_line_ending();
        Ok(range)
    }

    fn replayed(&mut self, steps: Vec<(Edit, Buffer)>) -> Option<Range<usize>> {
        let mut last = None;
        for (inverse, buffer) in steps {
            last = Some(inverse.start..inverse.end);
            self.changed(&inverse, buffer);
        }
        last
    }

    fn changed(&mut self, inverse: &Edit, buffer: Buffer) {
        self.edits += 1;
        if let Some(syntax) = &mut self.syntax {
            syntax.edit(&buffer, inverse, self.edits);
        }
        self.diagnostics.edit(inverse);
        self.changes.push((self.edits, inverse.clone(), buffer));
        self.log.push_back((self.edits, inverse.clone()));
        self.trim_log();
    }

    pub fn revision(&self) -> u64 {
        self.edits
    }

    pub fn take_changes(&mut self) -> Vec<(u64, Edit, Buffer)> {
        std::mem::take(&mut self.changes)
    }

    pub fn track(&mut self, provider: ProviderId) {
        self.pins.entry(provider).or_insert(self.edits);
    }

    pub fn untrack(&mut self, provider: ProviderId) {
        self.pins.remove(&provider);
        self.diagnostics.clear(provider);
        self.trim_log();
    }

    pub fn set_diagnostics(
        &mut self,
        provider: ProviderId,
        revision: u64,
        mut items: Vec<Diagnostic>,
    ) -> bool {
        if revision > self.edits || revision < self.log_base {
            return false;
        }
        for (_, inverse) in self.log.iter().filter(|(at, _)| *at > revision) {
            shift(items.iter_mut(), inverse);
        }
        self.diagnostics.set(provider, items, &self.buffer);
        if let Some(pin) = self.pins.get_mut(&provider) {
            *pin = (*pin).max(revision);
        }
        self.trim_log();
        true
    }

    pub fn providers(&self) -> impl Iterator<Item = ProviderId> + '_ {
        self.pins.keys().copied()
    }

    pub fn map_range(&self, revision: u64, range: Range<usize>) -> Option<Range<usize>> {
        if revision > self.edits || revision < self.log_base {
            return None;
        }
        Some(
            self.log
                .iter()
                .filter(|(at, _)| *at > revision)
                .fold(range, |range, (_, inverse)| shift_range(&range, inverse)),
        )
    }

    fn trim_log(&mut self) {
        let floor = self
            .pins
            .values()
            .copied()
            .min()
            .unwrap_or(self.edits)
            .max(self.log_base)
            .max(self.edits.saturating_sub(MAX_PENDING_REVISIONS));
        while self.log.front().is_some_and(|(at, _)| *at <= floor) {
            self.log.pop_front();
        }
        self.log_base = floor;
    }

    pub fn diagnostics(&self) -> &Diagnostics {
        &self.diagnostics
    }

    pub fn set_syntax(&mut self, syntax: Option<Syntax>) {
        self.untrack(ProviderId::SYNTAX);
        if syntax.is_some() {
            self.track(ProviderId::SYNTAX);
        }
        self.syntax = syntax;
    }

    pub fn syntax(&self) -> Option<&Syntax> {
        self.syntax.as_ref()
    }

    pub fn start_parse(&mut self) -> Option<ParseJob> {
        self.syntax.as_mut()?.start_parse(&self.buffer, self.edits)
    }

    pub fn finish_parse(&mut self, mut parsed: Parsed) -> bool {
        let Some(syntax) = &mut self.syntax else {
            return false;
        };
        if !syntax.owns(&parsed) {
            return false;
        }
        let revision = parsed.revision();
        let errors = parsed.take_errors();
        let again = syntax.finish(parsed);
        self.set_diagnostics(ProviderId::SYNTAX, revision, errors);
        again
    }

    pub fn set_line_ending(&mut self, ending: LineEnding) {
        self.line_ending = ending;
    }

    fn sync_line_ending(&mut self) {
        if let Some(ending) = LineEnding::of_first_line(&self.buffer) {
            self.line_ending = ending;
        }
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

    const LSP: ProviderId = ProviderId(1);
    const LINTER: ProviderId = ProviderId(2);

    fn warning(range: Range<usize>) -> Diagnostic {
        Diagnostic {
            range,
            severity: crate::Severity::Warning,
            message: "unused".into(),
            source: None,
        }
    }

    fn ranges(doc: &Document) -> Vec<Range<usize>> {
        doc.diagnostics().iter().map(|d| d.range.clone()).collect()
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
    fn reads_line_ending_of_first_line() {
        assert_eq!(
            LineEnding::of_first_line(&Buffer::new("a\nb\r\n")),
            Some(LineEnding::LF)
        );
        assert_eq!(
            LineEnding::of_first_line(&Buffer::new("é\r\nb")),
            Some(LineEnding::CRLF)
        );
        assert_eq!(
            LineEnding::of_first_line(&Buffer::new("\nb")),
            Some(LineEnding::LF)
        );
        assert_eq!(LineEnding::of_first_line(&Buffer::new("a\rb")), None);
        assert_eq!(LineEnding::of_first_line(&Buffer::new("abc")), None);
    }

    #[test]
    fn undo_and_redo_follow_converted_line_endings() {
        let mut doc = Document::new();
        doc.apply(insert(0, "a\nb")).unwrap();
        doc.break_group();
        doc.apply(Edit {
            start: 0,
            end: 3,
            text: "a\r\nb".into(),
        })
        .unwrap();
        doc.set_line_ending(LineEnding::CRLF);

        doc.undo().unwrap();
        assert_eq!(doc.line_ending(), LineEnding::LF);
        doc.redo().unwrap();
        assert_eq!(doc.line_ending(), LineEnding::CRLF);
    }

    #[test]
    fn undo_keeps_chosen_line_ending_without_line_breaks() {
        let mut doc = Document::new();
        doc.set_line_ending(LineEnding::LF);
        doc.apply(insert(0, "abc")).unwrap();
        doc.undo().unwrap();
        assert_eq!(doc.line_ending(), LineEnding::LF);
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
    fn diagnostics_follow_edits_undo_and_redo() {
        let mut doc = Document::new();
        doc.apply(insert(0, "let x = 1")).unwrap();
        doc.break_group();
        assert!(doc.set_diagnostics(LSP, doc.revision(), vec![warning(4..5)]));
        let range = |doc: &Document| doc.diagnostics().iter().next().unwrap().range.clone();

        doc.apply(insert(0, "pub ")).unwrap();
        assert_eq!(range(&doc), 8..9);
        doc.undo().unwrap();
        assert_eq!(range(&doc), 4..5);
        doc.redo().unwrap();
        assert_eq!(range(&doc), 8..9);
        assert_eq!(doc.buffer().text(8..9), "x");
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

    #[test]
    fn revision_only_goes_up() {
        let mut doc = Document::new();
        let before = doc.version();
        doc.apply(insert(0, "a")).unwrap();
        assert_eq!(doc.revision(), 1);
        doc.undo().unwrap();
        assert_eq!(doc.version(), before);
        assert_eq!(doc.revision(), 2);
        doc.redo().unwrap();
        assert_eq!(doc.revision(), 3);
    }

    #[test]
    fn take_changes_returns_each_edit_once_in_order() {
        let mut doc = Document::new();
        doc.apply(insert(0, "ab")).unwrap();
        doc.undo().unwrap();
        let changes = doc.take_changes();
        let summary: Vec<(u64, usize, usize, &str, String)> = changes
            .iter()
            .map(|(at, e, text)| (*at, e.start, e.end, e.text.as_str(), text.to_string()))
            .collect();
        assert_eq!(
            summary,
            [
                (1, 0, 2, "", "ab".to_string()),
                (2, 0, 0, "ab", String::new())
            ]
        );
        assert!(doc.take_changes().is_empty());
    }

    #[test]
    fn late_results_are_shifted_through_later_edits() {
        let mut doc = Document::new();
        doc.apply(insert(0, "let x = 1")).unwrap();
        doc.track(LSP);
        let asked = doc.revision();
        doc.apply(insert(0, "pub ")).unwrap();
        doc.apply(insert(13, ";")).unwrap();

        assert!(doc.set_diagnostics(LSP, asked, vec![warning(4..5), warning(9..9)]));
        assert_eq!(ranges(&doc), [8..9, 14..14]);
        assert_eq!(doc.buffer().text(8..9), "x");
    }

    #[test]
    fn ranges_from_older_revisions_follow_later_edits() {
        let mut doc = Document::new();
        doc.apply(insert(0, "let x = 1")).unwrap();
        doc.track(LSP);
        let asked = doc.revision();
        doc.apply(insert(0, "pub ")).unwrap();
        doc.apply(insert(9, "yz")).unwrap();
        assert_eq!(doc.map_range(asked, 4..5), Some(8..9));
        assert_eq!(doc.map_range(asked, 0..9), Some(4..15));
        assert_eq!(doc.buffer().text(8..11), "xyz");
        assert_eq!(doc.map_range(doc.revision(), 0..3), Some(0..3));
        assert_eq!(doc.map_range(doc.revision() + 1, 0..3), None);
    }

    #[test]
    fn a_silent_provider_only_holds_back_a_bounded_log() {
        let mut doc = Document::new();
        doc.track(LSP);
        let asked = doc.revision();
        for _ in 0..MAX_PENDING_REVISIONS + 10 {
            doc.apply(insert(0, "x")).unwrap();
        }
        assert_eq!(doc.log.len() as u64, MAX_PENDING_REVISIONS);
        assert!(!doc.set_diagnostics(LSP, asked, vec![warning(0..1)]));
        let recent = doc.revision() - MAX_PENDING_REVISIONS;
        assert!(doc.set_diagnostics(LSP, recent, vec![warning(0..1)]));
    }

    #[test]
    fn results_the_log_cannot_map_are_dropped() {
        let mut doc = Document::new();
        doc.apply(insert(0, "abc")).unwrap();
        let old = doc.revision();
        doc.apply(insert(0, "x")).unwrap();

        assert!(!doc.set_diagnostics(LSP, old, vec![warning(0..1)]));
        assert!(!doc.set_diagnostics(LSP, doc.revision() + 1, vec![warning(0..1)]));
        assert!(doc.diagnostics().is_empty());
        assert!(doc.set_diagnostics(LSP, doc.revision(), vec![warning(0..1)]));
    }

    #[test]
    fn the_log_is_kept_for_the_slowest_provider() {
        let mut doc = Document::new();
        doc.apply(insert(0, "abc")).unwrap();
        doc.track(LSP);
        doc.track(LINTER);
        let start = doc.revision();
        doc.apply(insert(0, "x")).unwrap();

        assert!(doc.set_diagnostics(LSP, doc.revision(), vec![warning(1..2)]));
        assert!(doc.set_diagnostics(LINTER, start, vec![warning(0..1)]));
        assert_eq!(ranges(&doc), [1..2, 1..2]);

        doc.apply(insert(0, "y")).unwrap();
        doc.untrack(LINTER);
        assert_eq!(ranges(&doc), [2..3]);
        assert!(!doc.set_diagnostics(LSP, start, vec![warning(0..1)]));
    }

    #[test]
    fn providers_do_not_overwrite_each_other() {
        let mut doc = Document::new();
        doc.apply(insert(0, "abcdef")).unwrap();
        assert!(doc.set_diagnostics(LSP, doc.revision(), vec![warning(0..1)]));
        assert!(doc.set_diagnostics(LINTER, doc.revision(), vec![warning(3..4)]));
        assert_eq!(doc.diagnostics().iter().count(), 2);

        assert!(doc.set_diagnostics(LSP, doc.revision(), Vec::new()));
        assert_eq!(ranges(&doc), [3..4]);
    }

    fn rust_syntax() -> Syntax {
        let mut parser = tree_sitter::Parser::new();
        parser
            .set_language(&tree_sitter_rust::LANGUAGE.into())
            .unwrap();
        Syntax::new(parser)
    }

    #[test]
    fn syntax_errors_from_a_late_parse_land_on_the_current_text() {
        let mut doc = Document::new();
        doc.apply(insert(0, "fn main() { let x = 1 }")).unwrap();
        doc.set_syntax(Some(rust_syntax()));
        let job = doc.start_parse().unwrap();
        doc.apply(insert(0, "// hi\n")).unwrap();

        assert!(doc.finish_parse(job.run()));
        let missing: Vec<Range<usize>> = doc
            .diagnostics()
            .iter()
            .filter(|d| d.message == "missing `;`")
            .map(|d| d.range.clone())
            .collect();
        assert_eq!(missing, [27..27]);
        assert_eq!(doc.buffer().text(26..28), "1 ");
    }

    #[test]
    fn replacing_the_syntax_drops_its_errors_and_stale_parses() {
        let mut doc = Document::new();
        doc.apply(insert(0, "fn main( {}")).unwrap();
        doc.set_syntax(Some(rust_syntax()));
        let job = doc.start_parse().unwrap();
        doc.finish_parse(job.run());
        assert!(!doc.diagnostics().is_empty());

        let stale = {
            doc.set_syntax(Some(rust_syntax()));
            let job = doc.start_parse().unwrap();
            doc.set_syntax(None);
            job.run()
        };
        assert!(doc.diagnostics().is_empty());
        assert!(!doc.finish_parse(stale));
        assert!(doc.diagnostics().is_empty());
    }
}

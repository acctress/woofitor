use std::sync::atomic::{AtomicU64, Ordering};
use tree_sitter::{InputEdit, Parser, Point, Tree};

use crate::{Buffer, Diagnostic, Edit, Severity};

pub struct Syntax {
    id: u64,
    parser: Option<Parser>,
    tree: Option<Tree>,
    parsed_at: Option<u64>,
    pending: Vec<(u64, InputEdit)>,
}

pub struct ParseJob {
    syntax: u64,
    parser: Parser,
    buffer: Buffer,
    old_tree: Option<Tree>,
    edits: u64,
}

pub struct Parsed {
    syntax: u64,
    parser: Parser,
    tree: Option<Tree>,
    edits: u64,
    errors: Vec<Diagnostic>,
}

impl Parsed {
    pub(crate) fn revision(&self) -> u64 {
        self.edits
    }

    pub(crate) fn take_errors(&mut self) -> Vec<Diagnostic> {
        std::mem::take(&mut self.errors)
    }
}

impl Syntax {
    pub fn new(parser: Parser) -> Self {
        static NEXT_ID: AtomicU64 = AtomicU64::new(0);
        Self {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            parser: Some(parser),
            tree: None,
            parsed_at: None,
            pending: Vec::new(),
        }
    }

    pub fn tree(&self) -> Option<&Tree> {
        self.tree.as_ref()
    }

    pub(crate) fn edit(&mut self, buffer: &Buffer, inverse: &Edit, edits: u64) {
        let edit = input_edit(buffer, inverse);
        if let Some(tree) = &mut self.tree {
            tree.edit(&edit);
        }
        self.pending.push((edits, edit));
    }

    pub(crate) fn start_parse(&mut self, buffer: &Buffer, edits: u64) -> Option<ParseJob> {
        if self.parsed_at == Some(edits) {
            return None;
        }
        let parser = self.parser.take()?;
        Some(ParseJob {
            syntax: self.id,
            parser,
            buffer: buffer.clone(),
            old_tree: self.tree.clone(),
            edits,
        })
    }

    pub(crate) fn owns(&self, parsed: &Parsed) -> bool {
        parsed.syntax == self.id
    }

    pub(crate) fn finish(&mut self, parsed: Parsed) -> bool {
        if parsed.syntax != self.id {
            return false;
        }
        let Parsed {
            parser,
            mut tree,
            edits,
            ..
        } = parsed;

        self.pending.retain(|(at, _)| *at > edits);
        if let Some(tree) = &mut tree {
            for (_, edit) in &self.pending {
                tree.edit(edit);
            }
        }

        self.parser = Some(parser);
        self.tree = tree;
        self.parsed_at = Some(edits);
        !self.pending.is_empty()
    }
}

impl ParseJob {
    pub fn run(mut self) -> Parsed {
        let buffer = &self.buffer;
        let tree = self.parser.parse_with_options(
            &mut |byte, _| buffer.chunk_at(byte),
            self.old_tree.as_ref(),
            None,
        );
        let errors = tree.as_ref().map(syntax_errors).unwrap_or_default();
        Parsed {
            syntax: self.syntax,
            parser: self.parser,
            tree,
            edits: self.edits,
            errors,
        }
    }
}

fn syntax_errors(tree: &Tree) -> Vec<Diagnostic> {
    let mut errors = Vec::new();
    let mut cursor = tree.walk();
    loop {
        let node = cursor.node();
        let message = if node.is_error() {
            Some("syntax error".to_string())
        } else if node.is_missing() {
            Some(format!("missing `{}`", node.kind()))
        } else {
            None
        };
        let reported = message.is_some();
        if let Some(message) = message {
            errors.push(Diagnostic {
                range: node.byte_range(),
                severity: Severity::Error,
                message,
                source: Some("tree-sitter".into()),
            });
        }
        if !reported && node.has_error() && cursor.goto_first_child() {
            continue;
        }
        loop {
            if cursor.goto_next_sibling() {
                break;
            }
            if !cursor.goto_parent() {
                return errors;
            }
        }
    }
}

fn input_edit(buffer: &Buffer, inverse: &Edit) -> InputEdit {
    let start_position = point(buffer.point(inverse.start));
    InputEdit {
        start_byte: inverse.start,
        old_end_byte: inverse.start + inverse.text.len(),
        new_end_byte: inverse.end,
        start_position,
        old_end_position: advance(start_position, &inverse.text),
        new_end_position: point(buffer.point(inverse.end)),
    }
}

fn point((row, column): (usize, usize)) -> Point {
    Point::new(row, column)
}

fn advance(start: Point, text: &str) -> Point {
    match text.rfind('\n') {
        Some(last) => Point::new(
            start.row + text.matches('\n').count(),
            text.len() - last - 1,
        ),
        None => Point::new(start.row, start.column + text.len()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(buffer: &mut Buffer, start: usize, end: usize, text: &str) -> InputEdit {
        let inverse = buffer
            .apply(Edit {
                start,
                end,
                text: text.into(),
            })
            .unwrap();
        input_edit(buffer, &inverse)
    }

    #[test]
    fn insertion_within_a_line() {
        let mut buffer = Buffer::new("ab\ncd");
        let edit = apply(&mut buffer, 4, 4, "xy");
        assert_eq!(
            (edit.start_byte, edit.old_end_byte, edit.new_end_byte),
            (4, 4, 6)
        );
        assert_eq!(edit.start_position, Point::new(1, 1));
        assert_eq!(edit.old_end_position, Point::new(1, 1));
        assert_eq!(edit.new_end_position, Point::new(1, 3));
    }

    #[test]
    fn multi_line_deletion_over_crlf() {
        let mut buffer = Buffer::new("ab\r\ncd\r\nef");
        let edit = apply(&mut buffer, 1, 9, "");
        assert_eq!(
            (edit.start_byte, edit.old_end_byte, edit.new_end_byte),
            (1, 9, 1)
        );
        assert_eq!(edit.start_position, Point::new(0, 1));
        assert_eq!(edit.old_end_position, Point::new(2, 1));
        assert_eq!(edit.new_end_position, Point::new(0, 1));
    }

    #[test]
    fn replacement_spanning_lines() {
        let mut buffer = Buffer::new("one\ntwo\nthree");
        let edit = apply(&mut buffer, 2, 6, "X\nYY\nZ");
        assert_eq!(edit.start_position, Point::new(0, 2));
        assert_eq!(edit.old_end_position, Point::new(1, 2));
        assert_eq!(edit.new_end_position, Point::new(2, 1));
    }

    #[test]
    fn lone_cr_is_not_a_row_break() {
        let buffer = Buffer::new("a\rb\nc");
        assert_eq!(buffer.point(2), (0, 2));
        assert_eq!(buffer.point(4), (1, 0));
    }

    fn rust_parser() -> Parser {
        let mut parser = Parser::new();
        parser
            .set_language(&tree_sitter_rust::LANGUAGE.into())
            .unwrap();
        parser
    }

    fn full_parse(buffer: &Buffer) -> String {
        rust_parser()
            .parse(buffer.to_string(), None)
            .unwrap()
            .root_node()
            .to_sexp()
    }

    fn parse_now(syntax: &mut Syntax, buffer: &Buffer, edits: u64) -> bool {
        let job = syntax.start_parse(buffer, edits).unwrap();
        syntax.finish(job.run())
    }

    #[test]
    fn incremental_parse_matches_full_parse() {
        let mut buffer = Buffer::new("fn main() {\n    let x = 1;\n}\n");
        let mut syntax = Syntax::new(rust_parser());
        assert!(!parse_now(&mut syntax, &buffer, 0));

        let inverse = buffer
            .apply(Edit {
                start: 24,
                end: 25,
                text: "foo(\"a\nb\")".into(),
            })
            .unwrap();
        syntax.edit(&buffer, &inverse, 1);
        assert!(!parse_now(&mut syntax, &buffer, 1));

        assert_eq!(
            syntax.tree().unwrap().root_node().to_sexp(),
            full_parse(&buffer)
        );
    }

    #[test]
    fn edits_during_a_parse_are_replayed() {
        let mut buffer = Buffer::new("fn a() {}\n");
        let mut syntax = Syntax::new(rust_parser());
        let job = syntax.start_parse(&buffer, 0).unwrap();
        assert!(syntax.start_parse(&buffer, 0).is_none());

        let inverse = buffer
            .apply(Edit {
                start: 10,
                end: 10,
                text: "fn b() {}\n".into(),
            })
            .unwrap();
        syntax.edit(&buffer, &inverse, 1);

        assert!(syntax.finish(job.run()));
        assert!(!parse_now(&mut syntax, &buffer, 1));
        assert_eq!(
            syntax.tree().unwrap().root_node().to_sexp(),
            full_parse(&buffer)
        );
    }

    #[test]
    fn stale_parse_from_replaced_syntax_is_ignored() {
        let buffer = Buffer::new("fn a() {}");
        let mut old = Syntax::new(rust_parser());
        let job = old.start_parse(&buffer, 0).unwrap();
        let mut new = Syntax::new(rust_parser());
        assert!(!new.finish(job.run()));
        assert!(new.tree().is_none());
    }

    fn errors_of(text: &str) -> Vec<Diagnostic> {
        let buffer = Buffer::new(text);
        let mut syntax = Syntax::new(rust_parser());
        syntax.start_parse(&buffer, 0).unwrap().run().take_errors()
    }

    #[test]
    fn valid_code_has_no_errors() {
        assert!(errors_of("fn main() {\n    let x = 1;\n}\n").is_empty());
    }

    #[test]
    fn broken_code_reports_errors_inside_the_text() {
        let text = "fn main( {\n    let x = 1\n}\n";
        let errors = errors_of(text);
        assert!(!errors.is_empty());
        for error in &errors {
            assert!(error.range.start <= error.range.end && error.range.end <= text.len());
            assert_eq!(error.severity, Severity::Error);
            assert_eq!(error.source.as_deref(), Some("tree-sitter"));
        }
    }

    #[test]
    fn missing_tokens_are_named() {
        let errors = errors_of("fn main() { let x = 1 }");
        assert!(
            errors
                .iter()
                .any(|e| e.message == "missing `;`" && e.range.is_empty()),
            "{errors:?}"
        );
    }
}

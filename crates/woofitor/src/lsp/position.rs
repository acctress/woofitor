use lsp_types::{Position, Range as LspRange, TextDocumentContentChangeEvent};
use std::ops::Range;

use woofitor_core::{Buffer, Edit};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    Utf8,
    Utf16,
}

impl Encoding {
    fn width(self, text: &str) -> usize {
        match self {
            Self::Utf8 => text.len(),
            Self::Utf16 => text.encode_utf16().count(),
        }
    }
}

pub fn position(buffer: &Buffer, offset: usize, encoding: Encoding) -> Position {
    let (row, col) = buffer.point(offset);
    let line_start = offset.min(buffer.len()) - col;
    let prefix = buffer.text(line_start..line_start + col);
    Position::new(row as u32, encoding.width(&prefix) as u32)
}

pub fn offset(buffer: &Buffer, position: Position, encoding: Encoding) -> usize {
    let Some(line_start) = buffer.line_start(position.line as usize) else {
        return buffer.len();
    };
    let line_end = buffer
        .line_start(position.line as usize + 1)
        .unwrap_or(buffer.len());
    let line = buffer.text(line_start..line_end);
    let line = line.trim_end_matches(['\n', '\r']);
    let wanted = position.character as usize;
    let mut units = 0;
    for (index, c) in line.char_indices() {
        if units >= wanted {
            return line_start + index;
        }
        units += match encoding {
            Encoding::Utf8 => c.len_utf8(),
            Encoding::Utf16 => c.len_utf16(),
        };
        if units > wanted {
            return line_start + index;
        }
    }
    line_start + line.len()
}

pub fn range(buffer: &Buffer, range: LspRange, encoding: Encoding) -> Range<usize> {
    let start = offset(buffer, range.start, encoding);
    let end = offset(buffer, range.end, encoding);
    start.min(end)..start.max(end)
}

pub fn change(
    buffer: &Buffer,
    inverse: &Edit,
    encoding: Encoding,
) -> TextDocumentContentChangeEvent {
    let start = position(buffer, inverse.start, encoding);
    TextDocumentContentChangeEvent {
        range: Some(LspRange::new(
            start,
            advance(start, &inverse.text, encoding),
        )),
        range_length: None,
        text: buffer.text(inverse.start..inverse.end),
    }
}

fn advance(start: Position, text: &str, encoding: Encoding) -> Position {
    match text.rfind('\n') {
        Some(last) => Position::new(
            start.line + text.matches('\n').count() as u32,
            encoding.width(&text[last + 1..]) as u32,
        ),
        None => Position::new(start.line, start.character + encoding.width(text) as u32),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "a😀b\r\nxé\n\nend";

    #[test]
    fn positions_count_the_right_units() {
        let buffer = Buffer::new(TEXT);
        assert_eq!(position(&buffer, 5, Encoding::Utf8), Position::new(0, 5));
        assert_eq!(position(&buffer, 5, Encoding::Utf16), Position::new(0, 3));
        assert_eq!(position(&buffer, 8, Encoding::Utf16), Position::new(1, 0));
        assert_eq!(position(&buffer, 11, Encoding::Utf16), Position::new(1, 2));
        assert_eq!(position(&buffer, 13, Encoding::Utf8), Position::new(3, 0));
        assert_eq!(position(&buffer, 99, Encoding::Utf8), Position::new(3, 3));
    }

    #[test]
    fn offsets_invert_positions() {
        let buffer = Buffer::new(TEXT);
        for encoding in [Encoding::Utf8, Encoding::Utf16] {
            for at in [0, 1, 5, 6, 8, 9, 11, 12, 13, 16] {
                assert_eq!(
                    offset(&buffer, position(&buffer, at, encoding), encoding),
                    at,
                    "{encoding:?} at {at}"
                );
            }
        }
    }

    #[test]
    fn offsets_clamp_and_never_split_characters() {
        let buffer = Buffer::new(TEXT);
        assert_eq!(offset(&buffer, Position::new(0, 2), Encoding::Utf16), 1);
        assert_eq!(offset(&buffer, Position::new(0, 3), Encoding::Utf8), 1);
        assert_eq!(offset(&buffer, Position::new(0, 99), Encoding::Utf8), 6);
        assert_eq!(offset(&buffer, Position::new(1, 99), Encoding::Utf16), 11);
        assert_eq!(offset(&buffer, Position::new(9, 0), Encoding::Utf8), 16);
    }

    #[test]
    fn changes_describe_the_replaced_range_in_old_coordinates() {
        for (start, end, text) in [
            (8, 8, "inserted"),
            (1, 11, ""),
            (0, 16, "all\nnew"),
            (6, 8, "\n"),
        ] {
            for encoding in [Encoding::Utf8, Encoding::Utf16] {
                let before = Buffer::new(TEXT);
                let mut after = before.clone();
                let inverse = after
                    .apply(Edit {
                        start,
                        end,
                        text: text.into(),
                    })
                    .unwrap();
                let change = change(&after, &inverse, encoding);
                let replaced = range(&before, change.range.unwrap(), encoding);
                assert_eq!(replaced, start..end, "{encoding:?} {start}..{end}");
                assert_eq!(change.text, text);
            }
        }
    }
}

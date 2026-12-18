pub mod buffer;
pub mod diagnostics;
pub mod document;
pub mod edit;
pub mod files;
pub mod fuzzy;
pub mod history;
mod lines;
pub mod search;
pub mod syntax;
mod word;

pub use buffer::Buffer;
pub use diagnostics::{Diagnostic, DiagnosticId, Diagnostics, ProviderId, Severity};
pub use document::{Document, DocumentError, LineEnding, MAX_PENDING_REVISIONS, Saved, Snapshot};
pub use edit::{Edit, EditError};
pub use lines::LineEdit;
pub use syntax::{ParseJob, Parsed, Syntax};

#[cfg(test)]
mod tests {
    use super::*;

    fn edit(start: usize, end: usize, text: &str) -> Edit {
        Edit {
            start,
            end,
            text: text.into(),
        }
    }

    #[test]
    fn inverse_restored() {
        for (s, e, t) in [
            (5, 5, "!"),
            (0, 6, ""),
            (6, 11, "mountaineer"),
            (6, 11, "😺"),
        ] {
            let mut buf = Buffer::new("hello world");
            let inv = buf.apply(edit(s, e, t)).unwrap();

            buf.apply(inv).unwrap();
            assert_eq!(buf.to_string(), "hello world");
        }
    }

    #[test]
    fn rejects_invalid_ranges() {
        let mut buf = Buffer::new("méow");
        for (start, end, error) in [
            (2, 1, EditError::Reversed),
            (0, 9, EditError::OutOfBounds),
            (2, 3, EditError::NoCharBound),
        ] {
            assert_eq!(buf.apply(edit(start, end, "")).unwrap_err(), error);
        }
        assert_eq!(buf.to_string(), "méow");
    }

    #[test]
    fn empty_line_gives_expected() {
        let buf = Buffer::new("");
        assert_eq!(buf.len_lines(), 1);
        assert_eq!(buf.line(0).unwrap(), "");
    }

    #[test]
    fn line_one_is() {
        let buf = Buffer::new("abc");
        assert_eq!(buf.len_lines(), 1);
        assert_eq!(buf.line(0).unwrap(), "abc");
    }

    #[test]
    fn two_lines() {
        let buf = Buffer::new("a\nb");
        assert_eq!(buf.len_lines(), 2);
        assert_eq!(buf.line(0).unwrap(), "a");
        assert_eq!(buf.line(1).unwrap(), "b");
    }

    #[test]
    fn empty_last_line() {
        let buf = Buffer::new("a\n");
        assert_eq!(buf.len_lines(), 2);
        assert_eq!(buf.line(0).unwrap(), "a");
        assert_eq!(buf.line(1).unwrap(), "");
    }

    #[test]
    fn line_strips_crlf() {
        let buf = Buffer::new("a\r\nb");
        assert_eq!(buf.len_lines(), 2);
        assert_eq!(buf.line(0).unwrap(), "a");
        assert_eq!(buf.line(1).unwrap(), "b");
    }

    #[test]
    fn line_out_of_range_is_none() {
        let buf = Buffer::new("a\nb");
        assert_eq!(buf.line(buf.len_lines()), None);
    }

    #[test]
    fn long_line_spanning_chunks() {
        let s = "x".repeat(10_000);
        let buf = Buffer::new(&format!("{s}\nend"));
        assert_eq!(buf.line(0).unwrap(), s);
        assert_eq!(buf.line(1).unwrap(), "end");
    }

    // #[test]
    // fn line_col_positions() {
    //     for (text, offset, expected) in [
    //         ("abc", 0, (0, 0)),
    //         ("abc", 2, (0, 2)),
    //         ("ab\ncd", 3, (1, 0)),
    //         ("ab\ncd", 4, (1, 1)),
    //         ("ab\ncd", 5, (1, 2)),
    //         ("a\r\nb", 3, (1, 0)),
    //         ("é\nx", 2, (0, 2)),
    //         ("", 0, (0, 0)),
    //     ] {
    //         let buf = Buffer::new(text);
    //         assert_eq!(
    //             buf.line_col(offset),
    //             Some(expected),
    //             "{text:?} at offset {offset}"
    //         );
    //     }
    // }

    // #[test]
    // fn line_col_out_of_range_is_none() {
    //     let buf = Buffer::new("ab");
    //     assert_eq!(buf.line_col(3), None);
    // }

    const WHATEVER: &str = "a\r\né😀";

    #[test]
    fn next_boundary_steps_chars_and_crlf() {
        let buf = Buffer::new(WHATEVER);
        let steps: Vec<usize> = std::iter::successors(Some(0), |&o| Some(buf.next_boundary(o)))
            .take(6)
            .collect();
        assert_eq!(steps, [0, 1, 3, 5, 9, 9]);
    }

    #[test]
    fn prev_boundary_steps_chars_and_crlf() {
        let buf = Buffer::new(WHATEVER);
        let steps: Vec<usize> = std::iter::successors(Some(9), |&o| Some(buf.prev_boundary(o)))
            .take(6)
            .collect();
        assert_eq!(steps, [9, 5, 3, 1, 0, 0]);
    }

    #[test]
    fn boundaries_on_empty_buffer() {
        let buf = Buffer::new("");
        assert_eq!(buf.next_boundary(0), 0);
        assert_eq!(buf.prev_boundary(0), 0);
    }

    #[test]
    fn utf16_round_trip() {
        let buf = Buffer::new(WHATEVER);
        for (byte, utf16) in [(0, 0), (3, 3), (5, 4), (9, 6)] {
            assert_eq!(buf.to_utf16(byte), utf16);
            assert_eq!(buf.from_utf16(utf16), byte);
        }
    }

    #[test]
    fn utf16_clamps_out_of_range() {
        let buf = Buffer::new(WHATEVER);
        assert_eq!(buf.to_utf16(99), 6);
        assert_eq!(buf.from_utf16(99), 9);
        assert_eq!(Buffer::new("").to_utf16(0), 0);
        assert_eq!(Buffer::new("").from_utf16(5), 0);
    }

    #[test]
    fn line_start_inverts_point() {
        let buf = Buffer::new("ab\r\ncd\n\nx\ry");
        for offset in [0, 2, 4, 5, 7, 8, 9, 11] {
            let (row, col) = buf.point(offset);
            assert_eq!(buf.line_start(row).unwrap() + col, offset);
        }
        assert_eq!(buf.line_start(3), Some(8));
        assert_eq!(buf.line_start(4), None);
        assert_eq!(Buffer::new("").line_start(0), Some(0));
    }

    #[test]
    fn text_slices_bytes() {
        let buf = Buffer::new(WHATEVER);
        assert_eq!(buf.text(3..9), "é😀");
        assert_eq!(buf.text(0..0), "");
    }

    const LINES: &str = "héllo\r\nab\r\n😀xyz";

    #[test]
    fn offset_at_counts_chars_and_clamps() {
        let buf = Buffer::new(LINES);
        assert_eq!(buf.offset_at(0, 2), 3);
        assert_eq!(buf.offset_at(1, 99), 10);
        assert_eq!(buf.offset_at(2, 1), 16);
        assert_eq!(buf.offset_at(99, 0), 12);
        assert_eq!(Buffer::new("").offset_at(0, 5), 0);
    }

    #[test]
    fn char_col_inverts_offset_at() {
        let buf = Buffer::new(LINES);
        for (line, col) in [(0, 0), (0, 2), (0, 5), (1, 2), (2, 1), (2, 4)] {
            assert_eq!(buf.char_col(buf.offset_at(line, col)), col);
        }
        assert_eq!(Buffer::new("").char_col(0), 0);
    }

    #[test]
    fn line_range_includes_the_line_break() {
        let buf = Buffer::new("ab\r\ncd\nef");
        assert_eq!(buf.line_range_at(1), 0..4);
        assert_eq!(buf.line_range_at(4), 4..7);
        assert_eq!(buf.line_range_at(9), 7..9);
        assert_eq!(buf.line_range_at(99), 7..9);
        assert_eq!(Buffer::new("").line_range_at(0), 0..0);
    }
}

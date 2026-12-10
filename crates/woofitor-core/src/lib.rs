pub mod buffer;
pub mod edit;
pub mod history;

pub use buffer::Buffer;
pub use edit::{Edit, EditError};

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

    #[test]
    fn line_col_positions() {
        for (text, offset, expected) in [
            ("abc", 0, (0, 0)),
            ("abc", 2, (0, 2)),
            ("ab\ncd", 3, (1, 0)),
            ("ab\ncd", 4, (1, 1)),
            ("ab\ncd", 5, (1, 2)),
            ("a\r\nb", 3, (1, 0)),
            ("é\nx", 2, (0, 2)),
            ("", 0, (0, 0)),
        ] {
            let buf = Buffer::new(text);
            assert_eq!(
                buf.line_col(offset),
                Some(expected),
                "{text:?} at offset {offset}"
            );
        }
    }

    #[test]
    fn line_col_out_of_range_is_none() {
        let buf = Buffer::new("ab");
        assert_eq!(buf.line_col(3), None);
    }
}

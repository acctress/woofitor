use std::ops::Range;

use crate::Buffer;
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum CharClass {
    Space,
    Punct,
    Word,
}

pub(crate) fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn class(c: char) -> CharClass {
    if c.is_whitespace() {
        CharClass::Space
    } else if is_word_char(c) {
        CharClass::Word
    } else {
        CharClass::Punct
    }
}

impl Buffer {
    pub fn next_word_end(&self, offset: usize) -> usize {
        let (start, text, col) = self.line_around(offset);
        if col >= text.len() {
            return self.next_boundary(offset);
        }

        let rest = &text[col..];
        let mut chars = rest
            .char_indices()
            .skip_while(|&(_, c)| class(c) == CharClass::Space)
            .peekable();
        let Some(&(_, first)) = chars.peek() else {
            return start + text.len();
        };
        let run = class(first);
        let end = chars
            .find(|&(_, c)| class(c) != run)
            .map_or(rest.len(), |(i, _)| i);
        start + col + end
    }
    pub fn prev_word_start(&self, offset: usize) -> usize {
        let (start, text, col) = self.line_around(offset);
        if col == 0 {
            return self.prev_boundary(offset);
        }

        let before = &text[..col.min(text.len())];
        let mut chars = before
            .char_indices()
            .rev()
            .skip_while(|&(_, c)| class(c) == CharClass::Space)
            .peekable();
        let Some(&(_, last)) = chars.peek() else {
            return start;
        };
        let run = class(last);
        let begin = chars
            .find(|&(_, c)| class(c) != run)
            .map_or(0, |(i, c)| i + c.len_utf8());
        start + begin
    }
    pub fn word_at(&self, offset: usize) -> Range<usize> {
        let (start, text, col) = self.line_around(offset);
        let col = col.min(text.len());
        let before = text[..col].chars().next_back().map(class);
        let after = text[col..].chars().next().map(class);
        let target = match (before, after) {
            (None, None) => return start + col..start + col,
            (Some(b), Some(a)) => b.max(a),
            (Some(b), None) => b,
            (None, Some(a)) => a,
        };

        let begin = text[..col]
            .char_indices()
            .rev()
            .take_while(|&(_, c)| class(c) == target)
            .last()
            .map_or(col, |(i, _)| i);
        let end = text[col..]
            .char_indices()
            .find(|&(_, c)| class(c) != target)
            .map_or(text.len(), |(i, _)| col + i);
        start + begin..start + end
    }
    fn line_around(&self, offset: usize) -> (usize, String, usize) {
        let offset = offset.min(self.len());
        let (line, col) = self.line_col(offset).unwrap_or((0, 0));
        let text = self.line(line).unwrap_or_default();
        let start = offset - col;
        let col = if col < text.len() {
            text.floor_char_boundary(col)
        } else {
            col
        };
        (start, text, col)
    }
}

#[cfg(test)]
mod tests {
    use crate::Buffer;

    #[test]
    fn next_word_end_skips_spaces_then_one_run() {
        let buf = Buffer::new("let foo_bar = a.b;");
        assert_eq!(buf.next_word_end(0), 3);
        assert_eq!(buf.next_word_end(3), 11);
        assert_eq!(buf.next_word_end(11), 13);
        assert_eq!(buf.next_word_end(15), 16);
        assert_eq!(buf.next_word_end(18), 18);
    }

    #[test]
    fn prev_word_start_mirrors_next() {
        let buf = Buffer::new("let foo_bar = a.b;");
        assert_eq!(buf.prev_word_start(18), 17);
        assert_eq!(buf.prev_word_start(11), 4);
        assert_eq!(buf.prev_word_start(4), 0);
        assert_eq!(buf.prev_word_start(0), 0);
    }

    #[test]
    fn word_moves_cross_line_breaks_one_step() {
        let buf = Buffer::new("ab\r\ncd");
        assert_eq!(buf.next_word_end(2), 4);
        assert_eq!(buf.prev_word_start(4), 2);
    }

    #[test]
    fn trailing_spaces_go_to_line_end() {
        let buf = Buffer::new("ab   \ncd");
        assert_eq!(buf.next_word_end(2), 5);
        assert_eq!(buf.prev_word_start(9), 6);
    }

    #[test]
    fn word_at_picks_the_run_under_the_cursor() {
        let buf = Buffer::new("foo.bar  baz");
        assert_eq!(buf.word_at(1), 0..3);
        assert_eq!(buf.word_at(3), 0..3);
        assert_eq!(buf.word_at(4), 4..7);
        assert_eq!(buf.word_at(8), 7..9);
        assert_eq!(buf.word_at(12), 9..12);
    }

    #[test]
    fn word_at_handles_unicode_and_empty_lines() {
        let buf = Buffer::new("héllo wörld\n\nx");
        assert_eq!(buf.word_at(3), 0..6);
        assert_eq!(buf.word_at(2), 0..6);
        assert_eq!(buf.word_at(13), 7..13);
        assert_eq!(buf.word_at(14), 14..14);
    }
}

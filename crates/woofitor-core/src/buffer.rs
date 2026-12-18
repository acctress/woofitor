use crate::edit::{Edit, EditError};
use ropey::{LineType, Rope};
use std::fmt::Formatter;
use std::ops::Range;

#[derive(Clone)]
pub struct Buffer {
    rope: Rope,
}

impl Buffer {
    pub fn new(source: &str) -> Buffer {
        Buffer {
            rope: Rope::from_str(source),
        }
    }

    pub fn len(&self) -> usize {
        self.rope.len()
    }

    pub fn len_lines(&self) -> usize {
        self.rope.len_lines(LineType::LF_CR)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn line(&self, idx: usize) -> Option<String> {
        if idx >= self.len_lines() {
            return None;
        }

        let line = self.rope.line(idx, LineType::LF_CR).to_string();
        Some(line.trim_end_matches(['\n', '\r']).to_string())
    }

    pub fn line_col(&self, offset: usize) -> Option<(usize, usize)> {
        if offset > self.len() {
            return None;
        }

        let line = self.rope.byte_to_line_idx(offset, LineType::LF_CR);
        let line_start = self.rope.line_to_byte_idx(line, LineType::LF_CR);
        let col = offset - line_start;
        Some((line, col))
    }

    pub fn is_boundary(&self, offset: usize) -> bool {
        offset <= self.len() && self.rope.is_char_boundary(offset)
    }

    pub fn line_range_at(&self, offset: usize) -> Range<usize> {
        let line = self
            .rope
            .byte_to_line_idx(offset.min(self.len()), LineType::LF_CR);
        let start = self.rope.line_to_byte_idx(line, LineType::LF_CR);
        let end = if line + 1 < self.len_lines() {
            self.rope.line_to_byte_idx(line + 1, LineType::LF_CR)
        } else {
            self.len()
        };
        start..end
    }

    pub fn apply(&mut self, edit: Edit) -> Result<Edit, EditError> {
        match (edit.start, edit.end) {
            (s, e) if s > e => return Err(EditError::Reversed),
            (_, e) if e > self.rope.len() => return Err(EditError::OutOfBounds),
            (s, e) if !self.rope.is_char_boundary(s) || !self.rope.is_char_boundary(e) => {
                return Err(EditError::NoCharBound);
            }
            _ => {}
        }

        let original: String = self.rope.slice(edit.start..edit.end).to_string();
        self.rope.remove(edit.start..edit.end);
        self.rope.insert(edit.start, &edit.text);

        Ok(Edit {
            start: edit.start,
            end: edit.start + edit.text.len(),
            text: original,
        })
    }

    pub fn text(&self, range: Range<usize>) -> String {
        self.rope.slice(range).to_string()
    }

    pub fn prev_boundary(&self, offset: usize) -> usize {
        if offset == 0 {
            return 0;
        }

        let p = self.rope.floor_char_boundary(offset - 1);
        if p > 0 && self.rope.byte(p) == b'\n' && self.rope.byte(p - 1) == b'\r' {
            p - 1
        } else {
            p
        }
    }

    pub fn next_boundary(&self, offset: usize) -> usize {
        if offset >= self.len() {
            return self.len();
        }

        if self.rope.byte(offset) == b'\r'
            && offset + 1 < self.len()
            && self.rope.byte(offset + 1) == b'\n'
        {
            offset + 2
        } else {
            self.rope.ceil_char_boundary(offset + 1)
        }
    }

    pub fn offset_at(&self, line: usize, char_col: usize) -> usize {
        let line = line.min(self.len_lines().saturating_sub(1));
        let start = self.rope.line_to_byte_idx(line, LineType::LF_CR);
        let text = self.line(line).unwrap_or_default();
        let col = text
            .char_indices()
            .nth(char_col)
            .map_or(text.len(), |(i, _)| i);
        start + col
    }

    pub fn char_col(&self, offset: usize) -> usize {
        let (line, byte_col) = self.line_col(offset.min(self.len())).unwrap_or((0, 0));
        let text = self.line(line).unwrap_or_default();
        text.char_indices()
            .take_while(|&(i, _)| i < byte_col)
            .count()
    }

    pub fn to_utf16(&self, byte_idx: usize) -> usize {
        self.rope.byte_to_utf16_idx(byte_idx.min(self.len()))
    }

    pub fn write_to(&self, mut out: impl std::io::Write) -> std::io::Result<()> {
        for chunk in self.rope.chunks() {
            out.write_all(chunk.as_bytes())?;
        }
        Ok(())
    }

    pub fn from_utf16(&self, idx: usize) -> usize {
        self.rope.utf16_to_byte_idx(idx.min(self.rope.len_utf16()))
    }

    pub fn point(&self, offset: usize) -> (usize, usize) {
        let offset = offset.min(self.len());
        let row = self.rope.byte_to_line_idx(offset, LineType::LF);
        (row, offset - self.rope.line_to_byte_idx(row, LineType::LF))
    }

    pub fn line_start(&self, row: usize) -> Option<usize> {
        (row < self.rope.len_lines(LineType::LF))
            .then(|| self.rope.line_to_byte_idx(row, LineType::LF))
    }

    pub fn chunks_in(&self, range: Range<usize>) -> impl Iterator<Item = &[u8]> {
        self.rope.slice(range).chunks().map(str::as_bytes)
    }

    pub fn chunk_at(&self, offset: usize) -> &[u8] {
        if offset >= self.len() {
            return &[];
        }
        let (chunk, start) = self.rope.chunk(offset);
        &chunk.as_bytes()[offset - start..]
    }
}

impl std::fmt::Display for Buffer {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.rope)
    }
}

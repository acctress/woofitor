use crate::edit::{Edit, EditError};
use ropey::Rope;
use std::fmt::Formatter;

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

    pub fn is_empty(&self) -> bool {
        self.len() == 0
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
}

impl std::fmt::Display for Buffer {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.rope)
    }
}

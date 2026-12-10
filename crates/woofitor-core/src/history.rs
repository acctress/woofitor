use crate::{
    buffer::Buffer,
    edit::{Edit, EditError},
};

#[derive(Default)]
pub struct History {
    undo: Vec<Edit>,
    redo: Vec<Edit>,
}

impl History {
    pub fn apply(&mut self, buf: &mut Buffer, edit: Edit) -> Result<(), EditError> {
        let inv = buf.apply(edit)?;
        self.undo.push(inv);
        self.redo.clear();
        Ok(())
    }

    pub fn undo(&mut self, buf: &mut Buffer) -> Result<bool, EditError> {
        let Some(e) = self.undo.pop() else {
            return Ok(false);
        };
        let inv = buf.apply(e)?;
        self.redo.push(inv);
        Ok(true)
    }

    pub fn redo(&mut self, buf: &mut Buffer) -> Result<bool, EditError> {
        let Some(e) = self.redo.pop() else {
            return Ok(false);
        };
        let inv = buf.apply(e)?;
        self.undo.push(inv);
        Ok(true)
    }
}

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
    fn undo_redo_round_trip() {
        let mut buf = Buffer::new("hello world");
        let mut history = History::default();

        history.apply(&mut buf, edit(5, 5, ",")).unwrap();
        history.apply(&mut buf, edit(7, 12, "there")).unwrap();
        assert_eq!(buf.to_string(), "hello, there");

        assert!(history.undo(&mut buf).unwrap());
        assert_eq!(buf.to_string(), "hello, world");
        assert!(history.undo(&mut buf).unwrap());
        assert_eq!(buf.to_string(), "hello world");

        assert!(history.redo(&mut buf).unwrap());
        assert_eq!(buf.to_string(), "hello, world");
        assert!(history.redo(&mut buf).unwrap());
        assert_eq!(buf.to_string(), "hello, there");
    }

    #[test]
    fn new_edit_clears_redo() {
        let mut buf = Buffer::new("meow");
        let mut history = History::default();

        history.apply(&mut buf, edit(4, 4, "!")).unwrap();
        history.undo(&mut buf).unwrap();
        history.apply(&mut buf, edit(0, 4, "woof")).unwrap();

        assert!(!history.redo(&mut buf).unwrap());
        assert_eq!(buf.to_string(), "woof");
    }

    #[test]
    fn empty_stacks_return_false() {
        let mut buf = Buffer::new("meow");
        let mut history = History::default();

        assert!(!history.undo(&mut buf).unwrap());
        assert!(!history.redo(&mut buf).unwrap());
        assert_eq!(buf.to_string(), "meow");
    }

    #[test]
    fn invalid_edit_keeps_history() {
        let mut buf = Buffer::new("meow");
        let mut history = History::default();

        history.apply(&mut buf, edit(4, 4, "!")).unwrap();
        history.undo(&mut buf).unwrap();

        assert_eq!(
            history.apply(&mut buf, edit(0, 99, "")).unwrap_err(),
            EditError::OutOfBounds
        );
        assert!(history.redo(&mut buf).unwrap());
        assert_eq!(buf.to_string(), "meow!");
    }
}

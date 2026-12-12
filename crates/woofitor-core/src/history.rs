use crate::{
    buffer::Buffer,
    edit::{Edit, EditError},
};
use std::ops::Range;

struct Entry {
    edit: Edit,
    state: u64,
}

pub struct History {
    undo: Vec<Entry>,
    redo: Vec<Entry>,
    sealed: bool,
    state: u64,
    next_state: u64,
    saved: Option<u64>,
}

impl Default for History {
    fn default() -> Self {
        Self {
            undo: Vec::new(),
            redo: Vec::new(),
            sealed: false,
            state: 0,
            next_state: 1,
            saved: Some(0),
        }
    }
}

impl History {
    pub fn apply(&mut self, buf: &mut Buffer, edit: Edit) -> Result<(), EditError> {
        let inv = buf.apply(edit)?;
        self.redo.clear();

        let merged = !self.sealed
            && self
                .undo
                .last_mut()
                .is_some_and(|t| merge(&mut t.edit, &inv));
        if !merged {
            self.undo.push(Entry {
                edit: inv,
                state: self.state,
            });
        }

        self.state = self.next_state;
        self.next_state += 1;
        self.sealed = false;
        Ok(())
    }

    pub fn undo(&mut self, buf: &mut Buffer) -> Result<Option<Range<usize>>, EditError> {
        let Some(entry) = self.undo.pop() else {
            return Ok(None);
        };

        let change = entry.edit.start..entry.edit.start + entry.edit.text.len();
        let inv = buf.apply(entry.edit)?;
        self.redo.push(Entry {
            edit: inv,
            state: self.state,
        });
        self.state = entry.state;
        self.sealed = true;
        Ok(Some(change))
    }

    pub fn redo(&mut self, buf: &mut Buffer) -> Result<Option<Range<usize>>, EditError> {
        let Some(entry) = self.redo.pop() else {
            return Ok(None);
        };

        let change = entry.edit.start..entry.edit.start + entry.edit.text.len();
        let inv = buf.apply(entry.edit)?;
        self.undo.push(Entry {
            edit: inv,
            state: self.state,
        });
        self.state = entry.state;
        self.sealed = true;
        Ok(Some(change))
    }

    pub fn state(&self) -> u64 {
        self.state
    }

    pub fn break_group(&mut self) {
        self.sealed = true;
    }

    pub fn checkpoint(&mut self) -> u64 {
        self.sealed = true;
        self.state
    }

    pub fn mark_saved(&mut self, state: u64) {
        self.saved = Some(state);
    }

    pub fn is_saved(&self) -> bool {
        self.saved == Some(self.state)
    }
}

fn merge(top: &mut Edit, new: &Edit) -> bool {
    let rems = |e: &Edit| e.text.is_empty() && e.start < e.end;
    let ins = |e: &Edit| e.start == e.end && !e.text.is_empty();

    if rems(top) && rems(new) && new.start == top.end {
        top.end = new.end;
        return true;
    }

    if ins(top) && ins(new) {
        if new.start + new.text.len() == top.start {
            top.start = new.start;
            top.end = new.start;
            top.text.insert_str(0, &new.text);
            return true;
        }

        if new.start == top.start {
            top.text.push_str(&new.text);
            return true;
        }
    }

    false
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

        assert!(history.undo(&mut buf).unwrap().is_some());
        assert_eq!(buf.to_string(), "hello, world");
        assert!(history.undo(&mut buf).unwrap().is_some());
        assert_eq!(buf.to_string(), "hello world");

        assert!(history.redo(&mut buf).unwrap().is_some());
        assert_eq!(buf.to_string(), "hello, world");
        assert!(history.redo(&mut buf).unwrap().is_some());
        assert_eq!(buf.to_string(), "hello, there");
    }

    #[test]
    fn new_edit_clears_redo() {
        let mut buf = Buffer::new("meow");
        let mut history = History::default();

        history.apply(&mut buf, edit(4, 4, "!")).unwrap();
        history.undo(&mut buf).unwrap();
        history.apply(&mut buf, edit(0, 4, "woof")).unwrap();

        assert!(history.redo(&mut buf).unwrap().is_none());
        assert_eq!(buf.to_string(), "woof");
    }

    #[test]
    fn empty_stacks_return_none() {
        let mut buf = Buffer::new("meow");
        let mut history = History::default();

        assert!(history.undo(&mut buf).unwrap().is_none());
        assert!(history.redo(&mut buf).unwrap().is_none());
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
        assert!(history.redo(&mut buf).unwrap().is_some());
        assert_eq!(buf.to_string(), "meow!");
    }

    #[test]
    fn undo_returns_restored_range() {
        let mut buf = Buffer::new("hello world");
        let mut history = History::default();

        history.apply(&mut buf, edit(6, 11, "there")).unwrap();
        assert_eq!(history.undo(&mut buf).unwrap(), Some(6..11));
        assert_eq!(history.redo(&mut buf).unwrap(), Some(6..11));
    }

    #[test]
    fn new_history_is_saved() {
        assert!(History::default().is_saved());
    }

    #[test]
    fn undo_back_to_save_is_clean() {
        let mut buf = Buffer::new("meow");
        let mut history = History::default();

        history.apply(&mut buf, edit(4, 4, "!")).unwrap();
        assert!(!history.is_saved());
        history.undo(&mut buf).unwrap();
        assert!(history.is_saved());
        history.redo(&mut buf).unwrap();
        assert!(!history.is_saved());
    }

    #[test]
    fn typing_after_save_does_not_merge_into_saved_state() {
        let mut buf = Buffer::new("");
        let mut history = History::default();

        history.apply(&mut buf, edit(0, 0, "a")).unwrap();
        let saved = history.checkpoint();
        history.mark_saved(saved);
        history.apply(&mut buf, edit(1, 1, "b")).unwrap();
        assert!(!history.is_saved());
        history.undo(&mut buf).unwrap();
        assert!(history.is_saved());
        assert_eq!(buf.to_string(), "a");
    }

    #[test]
    fn diverging_after_undo_loses_saved_state() {
        let mut buf = Buffer::new("");
        let mut history = History::default();

        history.apply(&mut buf, edit(0, 0, "a")).unwrap();
        let saved = history.checkpoint();
        history.mark_saved(saved);
        history.undo(&mut buf).unwrap();
        history.apply(&mut buf, edit(0, 0, "b")).unwrap();
        assert!(!history.is_saved());
        history.undo(&mut buf).unwrap();
        assert!(!history.is_saved());
    }

    #[test]
    fn edits_during_a_save_keep_the_written_state() {
        let mut buf = Buffer::new("");
        let mut history = History::default();

        history.apply(&mut buf, edit(0, 0, "a")).unwrap();
        let writing = history.checkpoint();
        history.apply(&mut buf, edit(1, 1, "b")).unwrap();
        history.mark_saved(writing);
        assert!(!history.is_saved());

        history.undo(&mut buf).unwrap();
        assert!(history.is_saved());
        assert_eq!(buf.to_string(), "a");
    }

    #[test]
    fn same_stack_depth_with_different_text_is_not_saved() {
        let mut buf = Buffer::new("");
        let mut history = History::default();

        history.apply(&mut buf, edit(0, 0, "a")).unwrap();
        let writing = history.checkpoint();
        history.undo(&mut buf).unwrap();
        history.apply(&mut buf, edit(0, 0, "b")).unwrap();
        history.mark_saved(writing);
        assert!(!history.is_saved());
    }
}

use std::ops::Range;

use crate::{Buffer, Edit, LineEnding};

pub struct LineEdit {
    pub edit: Edit,
    pub shift: isize,
}

fn ends_with_break(text: &str) -> bool {
    text.ends_with('\n') || text.ends_with('\r')
}

fn strip_break(text: &str) -> &str {
    text.strip_suffix("\r\n")
        .or_else(|| text.strip_suffix('\n'))
        .or_else(|| text.strip_suffix('\r'))
        .unwrap_or(text)
}

impl Buffer {
    pub fn line_block(&self, sel: Range<usize>) -> Range<usize> {
        let (first, _) = self.line_col(sel.start.min(self.len())).unwrap_or((0, 0));
        let (mut last, end_col) = self.line_col(sel.end.min(self.len())).unwrap_or((0, 0));
        if sel.end > sel.start && end_col == 0 && last > first {
            last -= 1;
        }

        let start = self.offset_at(first, 0);
        let end = self.line_range_at(self.offset_at(last, 0)).end;
        start..end
    }

    pub fn duplicate_lines(&self, block: Range<usize>, ending: LineEnding, down: bool) -> LineEdit {
        let text = self.text(block.clone());
        let (at, inserted) = if ends_with_break(&text) {
            (block.start, text)
        } else {
            (block.end, format!("{}{text}", ending.as_str()))
        };
        let shift = if down { inserted.len() as isize } else { 0 };

        LineEdit {
            edit: Edit {
                start: at,
                end: at,
                text: inserted,
            },
            shift,
        }
    }

    pub fn move_lines(
        &self,
        block: Range<usize>,
        ending: LineEnding,
        down: bool,
    ) -> Option<LineEdit> {
        if down {
            if block.end >= self.len() {
                return None;
            }
            let next = self.line_range_at(block.end);
            let moved = self.text(block.clone());
            let below = self.text(next.clone());
            let (text, shift) = if ends_with_break(&below) {
                (format!("{below}{moved}"), below.len())
            } else {
                let joined = format!("{below}{}", ending.as_str());
                let shift = joined.len();
                (format!("{joined}{}", strip_break(&moved)), shift)
            };

            Some(LineEdit {
                edit: Edit {
                    start: block.start,
                    end: next.end,
                    text,
                },
                shift: shift as isize,
            })
        } else {
            if block.start == 0 {
                return None;
            }
            let prev = self.line_range_at(self.prev_boundary(block.start));
            let moved = self.text(block.clone());
            let above = self.text(prev.clone());
            let text = if ends_with_break(&moved) {
                format!("{moved}{above}")
            } else {
                format!("{moved}{}{}", ending.as_str(), strip_break(&above))
            };

            Some(LineEdit {
                edit: Edit {
                    start: prev.start,
                    end: block.end,
                    text,
                },
                shift: -((block.start - prev.start) as isize),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{Buffer, LineEnding};

    fn applied(text: &str, edit: crate::Edit) -> String {
        let mut buf = Buffer::new(text);
        buf.apply(edit).unwrap();
        buf.to_string()
    }

    #[test]
    fn block_covers_whole_lines_of_the_selection() {
        let buf = Buffer::new("aa\nbb\ncc");
        assert_eq!(buf.line_block(1..1), 0..3);
        assert_eq!(buf.line_block(1..4), 0..6);
        assert_eq!(buf.line_block(7..7), 6..8);
    }

    #[test]
    fn block_skips_a_line_the_selection_only_touches_at_column_zero() {
        let buf = Buffer::new("aa\nbb\ncc");
        assert_eq!(buf.line_block(0..3), 0..3);
        assert_eq!(buf.line_block(3..3), 3..6);
    }

    #[test]
    fn duplicate_keeps_breaks_and_shifts_down() {
        let buf = Buffer::new("aa\nbb");
        let dup = buf.duplicate_lines(0..3, LineEnding::LF, true);
        assert_eq!(applied("aa\nbb", dup.edit), "aa\naa\nbb");
        assert_eq!(dup.shift, 3);

        let last = buf.duplicate_lines(3..5, LineEnding::LF, false);
        assert_eq!(applied("aa\nbb", last.edit), "aa\nbb\nbb");
        assert_eq!(last.shift, 0);
    }

    #[test]
    fn move_down_swaps_with_next_line() {
        let buf = Buffer::new("aa\nbb\ncc");
        let mv = buf.move_lines(0..3, LineEnding::LF, true).unwrap();
        assert_eq!(applied("aa\nbb\ncc", mv.edit), "bb\naa\ncc");
        assert_eq!(mv.shift, 3);
    }

    #[test]
    fn move_down_into_last_line_moves_the_break() {
        let buf = Buffer::new("aa\r\nbb");
        let mv = buf.move_lines(0..4, LineEnding::CRLF, true).unwrap();
        assert_eq!(applied("aa\r\nbb", mv.edit), "bb\r\naa");
        assert_eq!(mv.shift, 4);
        assert!(buf.move_lines(4..6, LineEnding::CRLF, true).is_none());
    }

    #[test]
    fn move_up_swaps_with_previous_line() {
        let buf = Buffer::new("aa\nbb\ncc");
        let mv = buf.move_lines(3..6, LineEnding::LF, false).unwrap();
        assert_eq!(applied("aa\nbb\ncc", mv.edit), "bb\naa\ncc");
        assert_eq!(mv.shift, -3);

        let last = buf.move_lines(6..8, LineEnding::LF, false).unwrap();
        assert_eq!(applied("aa\nbb\ncc", last.edit), "aa\ncc\nbb");
        assert!(buf.move_lines(0..3, LineEnding::LF, false).is_none());
    }
}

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
}

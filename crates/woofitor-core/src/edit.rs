use std::fmt::Formatter;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    pub start: usize,
    pub end: usize,
    pub text: String,
}

#[derive(Debug, PartialEq)]
pub enum EditError {
    Reversed,
    OutOfBounds,
    NoCharBound,
}

impl std::fmt::Display for Edit {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        write!(f, "edit [{}..{}, \"{}\"]", self.start, self.end, self.text)
    }
}

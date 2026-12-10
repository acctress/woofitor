#[derive(Debug)]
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

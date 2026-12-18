use std::ops::Range;

use woofitor_core::Edit;

use crate::documents::DocumentId;

pub enum Query {
    Hover {
        document: DocumentId,
        revision: u64,
        offset: usize,
    },
    Completion {
        document: DocumentId,
        revision: u64,
        offset: usize,
        trigger: Option<char>,
    },
    Resolve {
        document: DocumentId,
        list: u64,
        index: usize,
    },
}

impl Query {
    pub fn document(&self) -> DocumentId {
        match self {
            Self::Hover { document, .. }
            | Self::Completion { document, .. }
            | Self::Resolve { document, .. } => *document,
        }
    }

    pub fn unanswered(&self) -> Answer {
        match self {
            Self::Hover { .. } => Answer::Hover(None),
            Self::Completion { revision, .. } => Answer::Completion(CompletionList {
                id: 0,
                revision: *revision,
                incomplete: false,
                items: Vec::new(),
            }),
            Self::Resolve { .. } => Answer::Resolved(Resolved::default()),
        }
    }
}

pub enum Answer {
    Hover(Option<HoverInfo>),
    Completion(CompletionList),
    Resolved(Resolved),
}

pub struct HoverInfo {
    pub range: Option<Range<usize>>,
    pub markdown: String,
}

#[derive(Clone)]
pub struct CompletionList {
    pub id: u64,
    pub revision: u64,
    pub incomplete: bool,
    pub items: Vec<CompletionItem>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CompletionItem {
    pub label: String,
    pub detail: Option<String>,
    pub kind: Option<CompletionKind>,
    pub filter: String,
    pub sort: String,
    pub edit: Option<Edit>,
    pub insert: String,
    pub extra: Vec<Edit>,
    pub documentation: Option<String>,
}

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Resolved {
    pub detail: Option<String>,
    pub documentation: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompletionKind {
    Text,
    Method,
    Function,
    Constructor,
    Field,
    Variable,
    Class,
    Interface,
    Module,
    Property,
    Unit,
    Value,
    Enum,
    Keyword,
    Snippet,
    Color,
    File,
    Reference,
    Folder,
    EnumMember,
    Constant,
    Struct,
    Event,
    Operator,
    TypeParameter,
}

impl CompletionKind {
    pub fn letter(self) -> &'static str {
        match self {
            Self::Text => "t",
            Self::Method => "m",
            Self::Function => "f",
            Self::Constructor => "c",
            Self::Field | Self::Property => "p",
            Self::Variable | Self::Value | Self::Reference => "v",
            Self::Class | Self::Struct => "S",
            Self::Interface => "T",
            Self::Module | Self::File | Self::Folder => "M",
            Self::Unit => "u",
            Self::Enum => "E",
            Self::EnumMember => "e",
            Self::Keyword => "k",
            Self::Snippet => "s",
            Self::Color => "#",
            Self::Constant => "C",
            Self::Event => "!",
            Self::Operator => "o",
            Self::TypeParameter => "P",
        }
    }

    pub fn accent(self) -> &'static str {
        match self {
            Self::Method | Self::Function | Self::Constructor => "blue",
            Self::Field | Self::Property | Self::EnumMember => "cyan",
            Self::Variable | Self::Value | Self::Reference => "red",
            Self::Class | Self::Struct | Self::Interface | Self::Enum | Self::TypeParameter => {
                "yellow"
            }
            Self::Module | Self::File | Self::Folder => "purple",
            Self::Constant | Self::Unit | Self::Color => "orange",
            Self::Keyword | Self::Operator => "purple",
            Self::Snippet | Self::Text | Self::Event => "green",
        }
    }
}

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Capabilities {
    pub hover: bool,
    pub completion: Option<Vec<char>>,
    pub resolve: bool,
}

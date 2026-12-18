use lsp_types::{
    CompletionItemKind, CompletionTextEdit, Documentation, HoverContents, MarkedString,
    MarkupContent, MarkupKind, TextEdit,
};

use woofitor_core::{Buffer, Edit};

use super::position::{self, Encoding};
use crate::queries::{CompletionItem, CompletionKind};

pub fn hover_markdown(contents: HoverContents) -> String {
    match contents {
        HoverContents::Scalar(marked) => marked_markdown(marked),
        HoverContents::Array(items) => items
            .into_iter()
            .map(marked_markdown)
            .filter(|part| !part.trim().is_empty())
            .collect::<Vec<_>>()
            .join("\n\n---\n\n"),
        HoverContents::Markup(markup) => markup_markdown(markup),
    }
}

pub fn documentation_markdown(documentation: Documentation) -> String {
    match documentation {
        Documentation::String(text) => escape_markdown(&text),
        Documentation::MarkupContent(markup) => markup_markdown(markup),
    }
}

fn markup_markdown(markup: MarkupContent) -> String {
    match markup.kind {
        MarkupKind::Markdown => markup.value,
        MarkupKind::PlainText => escape_markdown(&markup.value),
    }
}

fn marked_markdown(marked: MarkedString) -> String {
    match marked {
        MarkedString::String(markdown) => markdown,
        MarkedString::LanguageString(code) => fenced(&code.language, &code.value),
    }
}

fn fenced(language: &str, code: &str) -> String {
    let longest = code.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat(longest.max(2) + 1);
    format!("{fence}{language}\n{code}\n{fence}")
}

pub fn escape_markdown(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\n' => escaped.push_str("\\\n"),
            '\r' => {}
            c if c.is_ascii_punctuation() => {
                escaped.push('\\');
                escaped.push(c);
            }
            c => escaped.push(c),
        }
    }
    escaped
}

pub fn edit(buffer: &Buffer, edit: TextEdit, encoding: Encoding) -> Edit {
    let range = position::range(buffer, edit.range, encoding);
    Edit {
        start: range.start,
        end: range.end,
        text: edit.new_text,
    }
}

pub fn completion_item(
    item: lsp_types::CompletionItem,
    buffer: &Buffer,
    encoding: Encoding,
) -> CompletionItem {
    let main = item.text_edit.map(|text_edit| match text_edit {
        CompletionTextEdit::Edit(text_edit) => edit(buffer, text_edit, encoding),
        CompletionTextEdit::InsertAndReplace(insert) => edit(
            buffer,
            TextEdit {
                range: insert.insert,
                new_text: insert.new_text,
            },
            encoding,
        ),
    });
    let detail = item.detail.or_else(|| {
        item.label_details
            .as_ref()
            .and_then(|details| details.description.clone())
    });
    CompletionItem {
        filter: item.filter_text.unwrap_or_else(|| item.label.clone()),
        sort: item.sort_text.unwrap_or_else(|| item.label.clone()),
        insert: item.insert_text.unwrap_or_else(|| item.label.clone()),
        kind: item.kind.and_then(completion_kind),
        detail,
        edit: main,
        extra: item
            .additional_text_edits
            .unwrap_or_default()
            .into_iter()
            .map(|text_edit| edit(buffer, text_edit, encoding))
            .collect(),
        documentation: item.documentation.map(documentation_markdown),
        label: item.label,
    }
}

fn completion_kind(kind: CompletionItemKind) -> Option<CompletionKind> {
    Some(match kind {
        CompletionItemKind::TEXT => CompletionKind::Text,
        CompletionItemKind::METHOD => CompletionKind::Method,
        CompletionItemKind::FUNCTION => CompletionKind::Function,
        CompletionItemKind::CONSTRUCTOR => CompletionKind::Constructor,
        CompletionItemKind::FIELD => CompletionKind::Field,
        CompletionItemKind::VARIABLE => CompletionKind::Variable,
        CompletionItemKind::CLASS => CompletionKind::Class,
        CompletionItemKind::INTERFACE => CompletionKind::Interface,
        CompletionItemKind::MODULE => CompletionKind::Module,
        CompletionItemKind::PROPERTY => CompletionKind::Property,
        CompletionItemKind::UNIT => CompletionKind::Unit,
        CompletionItemKind::VALUE => CompletionKind::Value,
        CompletionItemKind::ENUM => CompletionKind::Enum,
        CompletionItemKind::KEYWORD => CompletionKind::Keyword,
        CompletionItemKind::SNIPPET => CompletionKind::Snippet,
        CompletionItemKind::COLOR => CompletionKind::Color,
        CompletionItemKind::FILE => CompletionKind::File,
        CompletionItemKind::REFERENCE => CompletionKind::Reference,
        CompletionItemKind::FOLDER => CompletionKind::Folder,
        CompletionItemKind::ENUM_MEMBER => CompletionKind::EnumMember,
        CompletionItemKind::CONSTANT => CompletionKind::Constant,
        CompletionItemKind::STRUCT => CompletionKind::Struct,
        CompletionItemKind::EVENT => CompletionKind::Event,
        CompletionItemKind::OPERATOR => CompletionKind::Operator,
        CompletionItemKind::TYPE_PARAMETER => CompletionKind::TypeParameter,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use lsp_types::{LanguageString, Position, Range};

    #[test]
    fn hover_contents_become_markdown() {
        let code = MarkedString::LanguageString(LanguageString {
            language: "rust".into(),
            value: "fn a()".into(),
        });
        let note = MarkedString::String("docs".into());
        assert_eq!(
            hover_markdown(HoverContents::Array(vec![code, note])),
            "```rust\nfn a()\n```\n\n---\n\ndocs"
        );
        let plain = HoverContents::Markup(MarkupContent {
            kind: MarkupKind::PlainText,
            value: "a*b\nc".into(),
        });
        assert_eq!(hover_markdown(plain), "a\\*b\\\nc");
    }

    #[test]
    fn fences_outgrow_backticks_in_the_code() {
        assert_eq!(fenced("md", "a ```` b"), "`````md\na ```` b\n`````");
    }

    #[test]
    fn completion_items_take_defaults_from_the_label() {
        let buffer = Buffer::new("let é = fo");
        let item = lsp_types::CompletionItem {
            label: "foo".into(),
            kind: Some(CompletionItemKind::FUNCTION),
            text_edit: Some(CompletionTextEdit::Edit(TextEdit {
                range: Range::new(Position::new(0, 8), Position::new(0, 10)),
                new_text: "foo()".into(),
            })),
            additional_text_edits: Some(vec![TextEdit {
                range: Range::new(Position::new(0, 0), Position::new(0, 0)),
                new_text: "use x;\n".into(),
            }]),
            ..Default::default()
        };
        let converted = completion_item(item, &buffer, Encoding::Utf16);
        assert_eq!(converted.filter, "foo");
        assert_eq!(converted.sort, "foo");
        assert_eq!(converted.kind, Some(CompletionKind::Function));
        assert_eq!(
            converted.edit,
            Some(Edit {
                start: 9,
                end: 11,
                text: "foo()".into()
            })
        );
        assert_eq!(converted.extra[0].text, "use x;\n");
    }
}

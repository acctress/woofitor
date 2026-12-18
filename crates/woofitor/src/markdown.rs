use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, FontStyle, FontWeight, HighlightStyle, IntoElement, ParentElement, Rgba,
    StrikethroughStyle, Styled, StyledText, UnderlineStyle, div, px,
};
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use std::ops::Range;

use crate::settings::Settings;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
    pub link: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub style: Style,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Paragraph {
        spans: Vec<Span>,
        indent: usize,
        quote: bool,
    },
    Heading {
        spans: Vec<Span>,
    },
    Item {
        spans: Vec<Span>,
        indent: usize,
        marker: String,
    },
    Code {
        text: String,
        language: Option<String>,
        highlights: Vec<(Range<usize>, Rgba)>,
    },
    Rule,
}

#[derive(Default)]
struct Builder {
    blocks: Vec<Block>,
    spans: Vec<Span>,
    bold: usize,
    italic: usize,
    strike: usize,
    link: usize,
    quote: usize,
    heading: bool,
    lists: Vec<Option<u64>>,
    item: Option<(usize, String)>,
    code: Option<(Option<String>, String)>,
}

impl Builder {
    fn style(&self, code: bool) -> Style {
        Style {
            bold: self.bold > 0 || self.heading,
            italic: self.italic > 0,
            strike: self.strike > 0,
            code,
            link: self.link > 0,
        }
    }

    fn text(&mut self, text: &str, code: bool) {
        if let Some((_, block)) = &mut self.code {
            block.push_str(text);
            return;
        }
        let style = self.style(code);
        match self.spans.last_mut() {
            Some(last) if last.style == style => last.text.push_str(text),
            _ => self.spans.push(Span {
                text: text.to_owned(),
                style,
            }),
        }
    }

    fn flush(&mut self) {
        let item = self.item.take();
        if self.spans.is_empty() && item.is_none() {
            return;
        }
        let spans = std::mem::take(&mut self.spans);
        let indent = self.lists.len();
        self.blocks.push(match item {
            Some((indent, marker)) => Block::Item {
                spans,
                indent,
                marker,
            },
            None if self.heading => Block::Heading { spans },
            None => Block::Paragraph {
                spans,
                indent,
                quote: self.quote > 0,
            },
        });
    }

    fn event(&mut self, event: Event) {
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(text) | Event::Html(text) | Event::InlineHtml(text) => {
                self.text(&text, false)
            }
            Event::Code(text) => self.text(&text, true),
            Event::SoftBreak => self.text(" ", false),
            Event::HardBreak => self.text("\n", false),
            Event::Rule => {
                self.flush();
                self.blocks.push(Block::Rule);
            }
            _ => {}
        }
    }

    fn start(&mut self, tag: Tag) {
        match tag {
            Tag::Heading { .. } => {
                self.flush();
                self.heading = true;
            }
            Tag::CodeBlock(kind) => {
                self.flush();
                let language = match kind {
                    CodeBlockKind::Fenced(info) => {
                        info.split_whitespace().next().map(str::to_owned)
                    }
                    CodeBlockKind::Indented => None,
                };
                self.code = Some((language, String::new()));
            }
            Tag::List(start) => {
                self.flush();
                self.lists.push(start);
            }
            Tag::Item => {
                self.flush();
                let depth = self.lists.len().saturating_sub(1);
                let marker = match self.lists.last_mut() {
                    Some(Some(number)) => {
                        let marker = format!("{number}.");
                        *number += 1;
                        marker
                    }
                    _ => "•".to_owned(),
                };
                self.item = Some((depth, marker));
            }
            Tag::BlockQuote(_) => {
                self.flush();
                self.quote += 1;
            }
            Tag::Emphasis => self.italic += 1,
            Tag::Strong => self.bold += 1,
            Tag::Strikethrough => self.strike += 1,
            Tag::Link { .. } => self.link += 1,
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph | TagEnd::Item => self.flush(),
            TagEnd::Heading(_) => {
                self.flush();
                self.heading = false;
            }
            TagEnd::CodeBlock => {
                if let Some((language, mut text)) = self.code.take() {
                    if text.ends_with('\n') {
                        text.pop();
                    }
                    self.blocks.push(Block::Code {
                        text,
                        language,
                        highlights: Vec::new(),
                    });
                }
            }
            TagEnd::List(_) => {
                self.flush();
                self.lists.pop();
            }
            TagEnd::BlockQuote(_) => {
                self.flush();
                self.quote = self.quote.saturating_sub(1);
            }
            TagEnd::Emphasis => self.italic = self.italic.saturating_sub(1),
            TagEnd::Strong => self.bold = self.bold.saturating_sub(1),
            TagEnd::Strikethrough => self.strike = self.strike.saturating_sub(1),
            TagEnd::Link => self.link = self.link.saturating_sub(1),
            _ => {}
        }
    }
}

pub fn parse(markdown: &str) -> Vec<Block> {
    let mut builder = Builder::default();
    for event in Parser::new_ext(markdown, Options::ENABLE_STRIKETHROUGH) {
        builder.event(event);
    }
    builder.flush();
    builder.blocks
}

pub fn render(blocks: &[Block], settings: &Settings) -> Vec<AnyElement> {
    let theme = &settings.theme;
    let ui = &settings.ui;
    blocks
        .iter()
        .enumerate()
        .map(|(index, block)| {
            let code_before = index > 0 && matches!(blocks[index - 1], Block::Code { .. });
            let block_gap = if code_before { px(0.) } else { ui.space(2.) };
            let frame = div()
                .px(ui.space(4.))
                .when(index > 0, |frame| frame.pt(block_gap));
            match block {
                Block::Paragraph {
                    spans,
                    indent,
                    quote,
                } => frame
                    .child(
                        div()
                            .pl(ui.space(4.) * *indent as f32)
                            .when(*quote, |paragraph| {
                                paragraph
                                    .border_l_2()
                                    .border_color(theme.border)
                                    .pl(ui.space(4.) * *indent as f32 + ui.space(2.))
                                    .text_color(theme.text_muted)
                            })
                            .child(styled(spans, settings)),
                    )
                    .into_any_element(),
                Block::Heading { spans } => frame
                    .text_size(ui.text_large)
                    .child(styled(spans, settings))
                    .into_any_element(),
                Block::Item {
                    spans,
                    indent,
                    marker,
                } => frame
                    .when(
                        matches!(blocks.get(index.wrapping_sub(1)), Some(Block::Item { .. })),
                        |frame| frame.pt(ui.space(0.5)),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(ui.space(1.5))
                            .pl(ui.space(4.) * *indent as f32)
                            .child(
                                div()
                                    .flex_none()
                                    .text_color(theme.text_muted)
                                    .child(marker.clone()),
                            )
                            .child(div().min_w_0().child(styled(spans, settings))),
                    )
                    .into_any_element(),
                Block::Code {
                    text, highlights, ..
                } => {
                    frame
                        .child(StyledText::new(text.clone()).with_highlights(
                            highlights.iter().map(|(range, color)| {
                                (
                                    range.clone(),
                                    HighlightStyle {
                                        color: Some((*color).into()),
                                        ..Default::default()
                                    },
                                )
                            }),
                        ))
                        .into_any_element()
                }
                Block::Rule => div()
                    .when(index > 0, |rule| rule.mt(ui.space(3.)))
                    .mb(ui.space(1.))
                    .h(px(1.))
                    .bg(theme.border)
                    .into_any_element(),
            }
        })
        .collect()
}

fn styled(spans: &[Span], settings: &Settings) -> StyledText {
    let theme = &settings.theme;
    let link = theme.accent(Some("blue")).unwrap_or(theme.cursor);
    let mut text = String::new();
    let mut highlights: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
    for span in spans {
        let start = text.len();
        text.push_str(&span.text);
        let style = span.style;
        if style == Style::default() {
            continue;
        }
        highlights.push((
            start..text.len(),
            HighlightStyle {
                font_weight: style.bold.then_some(FontWeight::BOLD),
                font_style: style.italic.then_some(FontStyle::Italic),
                strikethrough: style.strike.then(|| StrikethroughStyle {
                    thickness: px(1.),
                    color: None,
                }),
                underline: style.link.then(|| UnderlineStyle {
                    thickness: px(1.),
                    color: Some(link.into()),
                    wavy: false,
                }),
                color: style.link.then(|| link.into()),
                background_color: style.code.then(|| theme.hover_bg.into()),
                ..Default::default()
            },
        ));
    }
    StyledText::new(text).with_highlights(highlights)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(text: &str) -> Span {
        Span {
            text: text.into(),
            style: Style::default(),
        }
    }

    #[test]
    fn rust_analyzer_style_hover_splits_into_blocks() {
        let blocks = parse("```rust\nfn main()\n```\n\n---\n\nRuns **the** program.");
        assert_eq!(
            blocks,
            [
                Block::Code {
                    text: "fn main()".into(),
                    language: Some("rust".into()),
                    highlights: Vec::new(),
                },
                Block::Rule,
                Block::Paragraph {
                    spans: vec![
                        plain("Runs "),
                        Span {
                            text: "the".into(),
                            style: Style {
                                bold: true,
                                ..Style::default()
                            }
                        },
                        plain(" program."),
                    ],
                    indent: 0,
                    quote: false,
                },
            ]
        );
    }

    #[test]
    fn lists_number_and_nest() {
        let blocks = parse("1. one\n2. two\n   - inner\n");
        let markers: Vec<(usize, &str)> = blocks
            .iter()
            .filter_map(|block| match block {
                Block::Item { indent, marker, .. } => Some((*indent, marker.as_str())),
                _ => None,
            })
            .collect();
        assert_eq!(markers, [(0, "1."), (0, "2."), (1, "•")]);
    }

    #[test]
    fn inline_code_and_breaks_keep_their_text() {
        let blocks = parse("use `Vec`\\\nnext");
        let Block::Paragraph { spans, .. } = &blocks[0] else {
            panic!("{blocks:?}");
        };
        let text: String = spans.iter().map(|span| span.text.as_str()).collect();
        assert_eq!(text, "use Vec\nnext");
        assert!(spans[1].style.code);
    }
}

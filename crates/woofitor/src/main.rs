use gpui::{
    App, AppContext, Bounds, Context, IntoElement, ParentElement, QuitMode, Render, Styled,
    TaskExt, Window, WindowBounds, WindowOptions, div, px, rgb, size, uniform_list,
};
use std::ops::Range;

use gpui_platform::application;
use woofitor_core::Buffer;

struct EditorView {
    buffer: Buffer,
}

impl Render for EditorView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .bg(rgb(0x151515))
            .text_sm()
            .text_color(rgb(0xefefef))
            .font_family("Consolas")
            .child(
                uniform_list(
                    "lines",
                    self.buffer.len_lines(),
                    cx.processor(|this, range: Range<usize>, _window, _cx| {
                        range
                            .map(|i| {
                                div()
                                    .h(px(20.))
                                    .whitespace_nowrap()
                                    .child(this.buffer.line(i).unwrap_or_default())
                            })
                            .collect::<Vec<_>>()
                    }),
                )
                .size_full(),
            )
    }
}

fn main() {
    application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(|cx: &mut App| {
            let bounds = Bounds::centered(None, size(px(500.0), px(500.0)), cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    ..Default::default()
                },
                |_, cx| {
                    cx.new(|_| EditorView {
                        buffer: Buffer::new(include_str!("main.rs")),
                    })
                },
            )
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}

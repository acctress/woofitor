use gpui::{
    App, AppContext, Bounds, Context, IntoElement, ParentElement, QuitMode, Render, Styled,
    TaskExt, Window, WindowBounds, WindowOptions, div, px, rgb, size,
};

use gpui_platform::application;
use woofitor_core::Buffer;

struct EditorView {
    buffer: Buffer,
}

impl Render for EditorView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .justify_center()
            .items_center()
            .bg(rgb(0x151515))
            .text_2xl()
            .text_color(rgb(0xefefef))
            .child(self.buffer.to_string())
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
                        buffer: Buffer::new("this is woofitor editor!"),
                    })
                },
            )
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}

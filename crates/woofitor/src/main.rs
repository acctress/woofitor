mod editor;
mod status_bar;
mod ui;
mod workspace;

use gpui::{
    App, AppContext, Bounds, Focusable, QuitMode, TaskExt, WindowBounds, WindowOptions, px, size,
};

use gpui_platform::application;
use woofitor_core::Buffer;

use workspace::Workspace;

fn main() {
    application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(|cx: &mut App| {
            let bounds = Bounds::centered(None, size(px(500.0), px(500.0)), cx);

            editor::bind_keys(cx);

            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    ..Default::default()
                },
                |window, cx| {
                    let view =
                        cx.new(|cx| Workspace::new(Buffer::new(include_str!("main.rs")), cx));

                    window.focus(&view.focus_handle(cx), cx);

                    view
                },
            )
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}

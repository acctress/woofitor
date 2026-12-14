mod command_palette;
mod context_menu;
mod editor;
mod find_bar;
mod go_to_line;
mod jobs;
mod keymap;
mod picker;
mod settings;
mod status_bar;
mod theme;
mod theme_selector;
mod ui;
mod workspace;
mod languages;

use gpui::{
    App, AppContext, Bounds, Focusable, QuitMode, TaskExt, WindowBounds, WindowOptions, px, size,
};

use gpui_platform::application;

use workspace::Workspace;

fn main() {
    application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(|cx: &mut App| {
            let bounds = Bounds::centered(None, size(px(500.0), px(500.0)), cx);

            cx.set_global(settings::Settings::load());
            keymap::load(cx);
            let jobs = cx.new(jobs::Jobs::new);
            cx.set_global(jobs::GlobalJobs(jobs));
            let languages = cx.new(languages::Languages::new);
            cx.set_global(languages::GlobalLanguages(languages));

            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    ..Default::default()
                },
                |window, cx| {
                    let view = cx.new(Workspace::new);
                    view.update(cx, |workspace, cx| match std::env::args_os().nth(1) {
                        Some(path) => workspace.open(path.into(), window, cx),
                        None => workspace.new_file(window, cx),
                    });

                    let workspace = view.downgrade();
                    window.on_window_should_close(cx, move |window, cx| {
                        workspace
                            .update(cx, |workspace, cx| {
                                workspace.request_window_close(window, cx)
                            })
                            .unwrap_or(true)
                    });

                    window.focus(&view.focus_handle(cx), cx);

                    view
                },
            )
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}

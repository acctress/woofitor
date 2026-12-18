mod command_palette;
mod context_menu;
mod documents;
mod editor;
mod find_bar;
mod go_to_line;
mod icons;
mod jobs;
mod keymap;
mod languages;
mod live_config;
mod lsp;
mod markdown;
mod picker;
mod plugins;
mod project;
mod queries;
mod quick_open;
mod settings;
mod status_bar;
mod theme;
mod theme_selector;
mod ui;
mod workspace;

use gpui::{
    App, AppContext, Bounds, Focusable, QuitMode, TaskExt, WindowBounds, WindowOptions, size,
};

use gpui_platform::application;

use workspace::Workspace;

fn main() {
    application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(|cx: &mut App| {
            let jobs = cx.new(jobs::Jobs::new);
            cx.set_global(jobs::GlobalJobs(jobs));
            let plugins = cx.new(plugins::Plugins::new);
            cx.set_global(plugins::GlobalPlugins(plugins));
            icons::register_font(cx);
            live_config::init(cx);

            let window = cx.global::<settings::Settings>().window.clone();
            let bounds = Bounds::centered(None, size(window.width, window.height), cx);
            let languages = cx.new(languages::Languages::new);
            cx.set_global(languages::GlobalLanguages(languages));
            lsp::init(cx);

            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    ..Default::default()
                },
                |window, cx| {
                    let view = cx.new(Workspace::new);
                    view.update(cx, |workspace, cx| match std::env::args_os().nth(1) {
                        Some(path) => workspace.open_path(path.into(), window, cx),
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

use gpui::{App, AppContext, BorrowAppContext, Context, SharedString, Window, actions};

use crate::live_config;
use crate::picker::{Picker, PickerDelegate, PickerItem};
use crate::settings::{
    ConfigChange, ConfigWrite, Settings, ThemeEntry, available_themes, config_dir,
};
use crate::workspace::Workspace;

actions!(theme_selector, [Toggle]);

struct ThemeSelector {
    themes: Vec<ThemeEntry>,
    original: ThemeEntry,
}

impl PickerDelegate for ThemeSelector {
    fn preview(&mut self, index: usize, _window: &mut Window, cx: &mut App) {
        apply(&self.themes[index], cx);
    }

    fn confirm(&mut self, index: usize, _window: &mut Window, cx: &mut App) {
        let chosen = &self.themes[index];
        apply(chosen, cx);
        let choice = ConfigWrite::new(ConfigChange::Theme(chosen.name.clone()));
        cx.background_spawn(async move {
            if let Err(err) = choice.save() {
                eprintln!("woofitor: couldn't save theme choice: {err}");
            }
        })
        .detach();
    }

    fn cancel(&mut self, _window: &mut Window, cx: &mut App) {
        apply(&self.original, cx);
        live_config::reload_settings(cx);
    }
}

fn apply(entry: &ThemeEntry, cx: &mut App) {
    cx.update_global::<Settings, _>(|settings, _| {
        settings.theme = entry.theme.clone();
        settings.theme_name = entry.name.clone();
    });
    cx.refresh_windows();
}

pub fn toggle(workspace: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
    if workspace.has_modal::<Picker<ThemeSelector>>() {
        workspace.dismiss_modal(window, cx);
        return;
    }

    let dir = config_dir();
    let colors = cx.global::<Settings>().colors.clone();
    let load = cx.background_spawn(async move { available_themes(dir.as_deref(), &colors) });
    cx.spawn_in(window, async move |this, cx| {
        let themes = load.await;
        this.update_in(cx, |workspace, window, cx| {
            if workspace.has_modal::<Picker<ThemeSelector>>() {
                return;
            }
            workspace.dismiss_modal(window, cx);

            let settings = cx.global::<Settings>();
            let original = ThemeEntry {
                name: settings.theme_name.clone(),
                variant: None,
                theme: settings.theme.clone(),
            };
            let selected = themes
                .iter()
                .position(|t| t.name == original.name)
                .unwrap_or(0);
            let items = themes
                .iter()
                .map(|t| PickerItem {
                    label: SharedString::from(t.name.clone()),
                    detail: t.variant.clone().map(SharedString::from),
                })
                .collect();

            workspace.toggle_modal(window, cx, |window, cx| {
                Picker::new(
                    ThemeSelector { themes, original },
                    items,
                    selected,
                    window,
                    cx,
                )
            });
        })
        .ok();
    })
    .detach();
}

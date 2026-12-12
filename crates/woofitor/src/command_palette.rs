use gpui::{Action, App, Context, FocusHandle, Global, SharedString, Window, actions};

use crate::picker::{Picker, PickerDelegate, PickerItem};
use crate::ui::shortcut_in_context;
use crate::workspace::Workspace;

actions!(command_palette, [Toggle]);

const HIDDEN_NAMESPACES: &[&str] = &["command_palette", "picker", "zed"];

#[derive(Default)]
struct RecentCommands(Vec<&'static str>);

impl Global for RecentCommands {}

struct Commands {
    actions: Vec<Box<dyn Action>>,
    target: Option<FocusHandle>,
}

impl PickerDelegate for Commands {
    fn confirm(&mut self, index: usize, window: &mut Window, cx: &mut App) {
        let action = self.actions[index].boxed_clone();
        let name = action.name();
        let recent = &mut cx.default_global::<RecentCommands>().0;
        recent.retain(|n| *n != name);
        recent.insert(0, name);

        if let Some(target) = &self.target {
            window.focus(target, cx);
        }
        window.dispatch_action(action, cx);
    }
}

pub fn toggle(workspace: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
    if workspace.has_modal::<Picker<Commands>>() {
        workspace.dismiss_modal(window, cx);
        return;
    }
    workspace.dismiss_modal(window, cx);

    let target = window.focused(cx);
    let contexts = window.context_stack();
    let recent = cx
        .try_global::<RecentCommands>()
        .map(|r| r.0.clone())
        .unwrap_or_default();

    let mut commands: Vec<(Option<usize>, String, Box<dyn Action>)> = window
        .available_actions(cx)
        .into_iter()
        .filter(|action| !HIDDEN_NAMESPACES.contains(&namespace(action.name())))
        .map(|action| {
            let rank = recent.iter().position(|n| *n == action.name());
            (rank, action_label(action.name()), action)
        })
        .collect();
    commands.sort_by(|a, b| {
        a.0.unwrap_or(usize::MAX)
            .cmp(&b.0.unwrap_or(usize::MAX))
            .then_with(|| a.1.cmp(&b.1))
    });
    commands.dedup_by(|a, b| a.2.name() == b.2.name());

    let items = commands
        .iter()
        .map(|(_, label, action)| PickerItem {
            label: SharedString::from(label.clone()),
            detail: shortcut_in_context(action.as_ref(), &contexts, cx).map(SharedString::from),
        })
        .collect();
    let actions = commands.into_iter().map(|(_, _, action)| action).collect();

    workspace.toggle_modal(window, cx, |window, cx| {
        Picker::new(Commands { actions, target }, items, 0, window, cx)
    });
}

fn namespace(name: &str) -> &str {
    name.rsplit_once("::")
        .map_or("", |(namespace, _)| namespace)
}

fn action_label(name: &str) -> String {
    let (namespace, action) = name.rsplit_once("::").unwrap_or(("", name));
    let action = split_camel_case(action);
    if namespace.is_empty() {
        return action;
    }
    let namespace = namespace
        .split("::")
        .flat_map(|part| part.split('_'))
        .filter(|word| !word.is_empty())
        .map(capitalize)
        .collect::<Vec<_>>()
        .join(" ");
    format!("{namespace}: {action}")
}

fn split_camel_case(word: &str) -> String {
    let chars: Vec<char> = word.chars().collect();
    let mut out = String::with_capacity(word.len() + 4);
    for (i, &c) in chars.iter().enumerate() {
        if i > 0 && c.is_uppercase() {
            let prev = chars[i - 1];
            let next_is_lower = chars.get(i + 1).is_some_and(|n| n.is_lowercase());
            if !prev.is_uppercase() || next_is_lower {
                out.push(' ');
            }
        }
        out.push(c);
    }
    out
}

fn capitalize(word: &str) -> String {
    let mut chars = word.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn humanizes_action_names() {
        assert_eq!(action_label("editor::MoveLineUp"), "Editor: Move Line Up");
        assert_eq!(action_label("find::ToggleRegex"), "Find: Toggle Regex");
        assert_eq!(action_label("lightsaber::Toggle"), "Lightsaber: Toggle");
        assert_eq!(
            action_label("command_palette::Toggle"),
            "Command Palette: Toggle"
        );
        assert_eq!(action_label("editor::SaveAs"), "Editor: Save As");
        assert_eq!(action_label("x::HTMLParse"), "X: HTML Parse");
        assert_eq!(action_label("editor::Utf8Decode"), "Editor: Utf8 Decode");
        assert_eq!(action_label("Bare"), "Bare");
    }

    #[test]
    fn namespace_is_everything_before_the_last_separator() {
        assert_eq!(namespace("editor::Save"), "editor");
        assert_eq!(namespace("a::b::C"), "a::b");
        assert_eq!(namespace("Bare"), "");
    }
}

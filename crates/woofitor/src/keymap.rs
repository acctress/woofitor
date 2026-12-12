use gpui::{Action, App, KeyBinding, KeyBindingContextPredicate, NoAction};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::rc::Rc;

use crate::settings::config_dir;

const DEFAULT_KEYMAP: &str = include_str!("../assets/keymap.toml");
const UNBIND: &str = "none";

#[derive(Deserialize)]
struct KeymapFile {
    #[serde(default)]
    binding: Vec<Block>,
}

#[derive(Deserialize)]
struct Block {
    context: Option<String>,
    keys: BTreeMap<String, String>,
}

pub fn load(cx: &mut App) {
    let mut bindings = parse(DEFAULT_KEYMAP, "built-in keymap", cx);

    if let Some(path) = config_dir()
        .map(|dir| dir.join("keymap.toml"))
        .filter(|p| p.exists())
    {
        match std::fs::read_to_string(&path) {
            Ok(source) => bindings.extend(parse(&source, &path.display().to_string(), cx)),
            Err(err) => eprintln!("woofitor: can't read {}: {err}", path.display()),
        }
    }

    cx.bind_keys(bindings);
}

fn parse(source: &str, origin: &str, cx: &App) -> Vec<KeyBinding> {
    let file: KeymapFile = match toml::from_str(source) {
        Ok(file) => file,
        Err(err) => {
            eprintln!("woofitor: ignoring {origin}: {err}");
            return Vec::new();
        }
    };

    let mut bindings = Vec::new();
    for block in file.binding {
        let predicate = match block
            .context
            .as_deref()
            .map(KeyBindingContextPredicate::parse)
        {
            None => None,
            Some(Ok(predicate)) => Some(Rc::new(predicate)),
            Some(Err(err)) => {
                eprintln!(
                    "woofitor: {origin}: skipping block with context {:?}: {err}",
                    block.context.unwrap_or_default()
                );
                continue;
            }
        };

        for (keys, action_name) in block.keys {
            let action = if action_name == UNBIND {
                Ok(NoAction.boxed_clone())
            } else {
                cx.build_action(&action_name, None)
                    .map_err(|err| err.to_string())
            };
            let binding = action.and_then(|action| {
                KeyBinding::load(&keys, action, predicate.clone(), false, None, cx)
                    .map_err(|err| err.to_string())
            });
            match binding {
                Ok(binding) => bindings.push(binding),
                Err(err) => {
                    eprintln!("woofitor: {origin}: skipping {keys:?} = {action_name:?}: {err}")
                }
            }
        }
    }
    bindings
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_keymap_parses() {
        let file: KeymapFile = toml::from_str(DEFAULT_KEYMAP).unwrap();
        assert!(!file.binding.is_empty());
        let actions: Vec<&str> = gpui::generate_list_of_all_registered_actions()
            .map(|action| action.name)
            .collect();
        for block in &file.binding {
            if let Some(context) = &block.context {
                assert!(
                    KeyBindingContextPredicate::parse(context).is_ok(),
                    "{context}"
                );
            }
            for (keys, action) in &block.keys {
                assert!(
                    action == UNBIND || actions.contains(&action.as_str()),
                    "{keys} = {action}"
                );
            }
        }
    }
}

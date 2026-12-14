use gpui::{Action, App, KeyBinding, KeyBindingContextPredicate, NoAction};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::Path;
use std::rc::Rc;

const DEFAULT_KEYMAP: &str = include_str!("../assets/keymap.toml");
pub const KEYMAP_FILE: &str = "keymap.toml";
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

pub struct UserKeymap {
    origin: String,
    source: String,
}

pub fn read(dir: Option<&Path>) -> Result<Option<UserKeymap>, String> {
    let Some(path) = dir.map(|d| d.join(KEYMAP_FILE)) else {
        return Ok(None);
    };
    match std::fs::read_to_string(&path) {
        Ok(source) => Ok(Some(UserKeymap {
            origin: path.display().to_string(),
            source,
        })),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(format!("{}: {err}", path.display())),
    }
}

pub fn apply(user: Option<&UserKeymap>, cx: &mut App) -> Result<Vec<String>, String> {
    let mut skipped = Vec::new();
    let mut bindings = parse(DEFAULT_KEYMAP, "built-in keymap", &mut skipped, cx)?;
    if let Some(user) = user {
        bindings.extend(parse(&user.source, &user.origin, &mut skipped, cx)?);
    }
    cx.clear_key_bindings();
    cx.bind_keys(bindings);
    Ok(skipped)
}

fn parse(
    source: &str,
    origin: &str,
    skipped: &mut Vec<String>,
    cx: &App,
) -> Result<Vec<KeyBinding>, String> {
    let file: KeymapFile = toml::from_str(source).map_err(|err| format!("{origin}: {err}"))?;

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
                skipped.push(format!(
                    "{origin}: skipping block with context {:?}: {err}",
                    block.context.unwrap_or_default()
                ));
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
                Err(err) => skipped.push(format!(
                    "{origin}: skipping {keys:?} = {action_name:?}: {err}"
                )),
            }
        }
    }
    Ok(bindings)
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

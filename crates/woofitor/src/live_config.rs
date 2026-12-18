use futures::StreamExt;
use futures::channel::mpsc::{self, UnboundedReceiver, UnboundedSender};
use gpui::{App, AsyncApp, Global};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use crate::icons::ICONS_FILE;
use crate::jobs::{GlobalJobs, JobId, JobState};
use crate::keymap::{self, KEYMAP_FILE, UserKeymap};
use crate::project::SETTLE;
use crate::settings::{CONFIG_FILE, Settings, config_dir};

const THEMES_DIR: &str = "themes";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Changes {
    settings: bool,
    keymap: bool,
}

impl Changes {
    const ALL: Self = Self {
        settings: true,
        keymap: true,
    };
    const SETTINGS: Self = Self {
        settings: true,
        keymap: false,
    };
    const KEYMAP: Self = Self {
        settings: false,
        keymap: true,
    };

    fn any(self) -> bool {
        self.settings || self.keymap
    }

    fn union(self, other: Self) -> Self {
        Self {
            settings: self.settings || other.settings,
            keymap: self.keymap || other.keymap,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Source {
    Settings,
    Keymap,
    Watcher,
}

impl Source {
    fn title(self) -> &'static str {
        match self {
            Self::Settings => "Settings",
            Self::Keymap => "Keymap",
            Self::Watcher => "Watching config",
        }
    }
}

#[derive(Default)]
struct LiveConfig {
    requests: Option<UnboundedSender<Changes>>,
    problems: BTreeMap<Source, JobId>,
}

impl Global for LiveConfig {}

type Reloaded = (
    Option<Result<Settings, String>>,
    Option<Result<Option<UserKeymap>, String>>,
);

pub fn init(cx: &mut App) {
    let dir = config_dir();
    let (settings, settings_problem) = match Settings::read(dir.as_deref()) {
        Ok(settings) => (settings, None),
        Err(err) => (Settings::built_in(), Some(err)),
    };
    cx.set_global(settings);
    let keymap_problem = load_keymap(dir.as_deref(), cx);

    cx.set_global(LiveConfig::default());
    report(Source::Settings, settings_problem, cx);
    report(Source::Keymap, keymap_problem, cx);

    if let Some(dir) = dir {
        let (requests, received) = mpsc::unbounded();
        cx.global_mut::<LiveConfig>().requests = Some(requests.clone());
        cx.spawn(async move |cx| watch(dir, requests, received, cx).await)
            .detach();
    }
}

pub fn reload_settings(cx: &App) {
    if let Some(requests) = cx
        .try_global::<LiveConfig>()
        .and_then(|live| live.requests.as_ref())
    {
        requests.unbounded_send(Changes::SETTINGS).ok();
    }
}

fn load_keymap(dir: Option<&Path>, cx: &mut App) -> Option<String> {
    let outcome = keymap::read(dir).and_then(|user| keymap::apply(user.as_ref(), cx));
    match outcome {
        Ok(skipped) => joined(skipped),
        Err(err) => {
            let skipped = keymap::apply(None, cx).expect("built-in keymap is valid");
            debug_assert!(skipped.is_empty());
            Some(err)
        }
    }
}

async fn watch(
    dir: PathBuf,
    requests: UnboundedSender<Changes>,
    mut received: UnboundedReceiver<Changes>,
    cx: &mut AsyncApp,
) {
    let started = {
        let dir = dir.clone();
        cx.background_executor()
            .spawn(async move { start_watcher(&dir, requests) })
            .await
    };
    let _watcher = match started {
        Ok(watcher) => Some(watcher),
        Err(err) => {
            cx.update(|cx| report(Source::Watcher, Some(err), cx));
            None
        }
    };

    while let Some(first) = received.next().await {
        cx.background_executor().timer(SETTLE).await;
        let mut changes = first;
        while let Ok(more) = received.try_recv() {
            changes = changes.union(more);
        }

        let read_dir = dir.clone();
        let reloaded: Reloaded = cx
            .background_executor()
            .spawn(async move {
                (
                    changes.settings.then(|| Settings::read(Some(&read_dir))),
                    changes.keymap.then(|| keymap::read(Some(&read_dir))),
                )
            })
            .await;
        cx.update(|cx| apply(reloaded, cx));
    }
}

fn start_watcher(
    dir: &Path,
    requests: UnboundedSender<Changes>,
) -> Result<RecommendedWatcher, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let root = dir.to_path_buf();
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<Event>| {
        let changes = changes_for_event(&event, &root);
        if changes.any() {
            requests.unbounded_send(changes).ok();
        }
    })
    .map_err(|e| e.to_string())?;
    watcher
        .watch(dir, RecursiveMode::Recursive)
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok(watcher)
}

fn apply((settings, keymap): Reloaded, cx: &mut App) {
    if let Some(result) = settings {
        match result {
            Ok(settings) => {
                cx.set_global(settings);
                cx.refresh_windows();
                report(Source::Settings, None, cx);
            }
            Err(err) => report(Source::Settings, Some(err), cx),
        }
    }
    if let Some(result) = keymap {
        let problem = match result.and_then(|user| keymap::apply(user.as_ref(), cx)) {
            Ok(skipped) => joined(skipped),
            Err(err) => Some(err),
        };
        report(Source::Keymap, problem, cx);
    }
}

fn report(source: Source, problem: Option<String>, cx: &mut App) {
    let jobs = cx.global::<GlobalJobs>().0.clone();
    let previous = cx.global_mut::<LiveConfig>().problems.remove(&source);
    let current = jobs.update(cx, |jobs, cx| {
        if let Some(id) = previous {
            jobs.dismiss(id, cx);
        }
        problem.map(|reason| {
            let id = jobs.start(source.title(), cx);
            jobs.update(id, JobState::Failed(reason.into()), cx);
            id
        })
    });
    if let Some(id) = current {
        cx.global_mut::<LiveConfig>().problems.insert(source, id);
    }
}

fn joined(problems: Vec<String>) -> Option<String> {
    (!problems.is_empty()).then(|| problems.join("\n"))
}

fn changes_for_event(event: &notify::Result<Event>, dir: &Path) -> Changes {
    let Ok(event) = event else {
        return Changes::ALL;
    };
    if matches!(event.kind, EventKind::Access(_)) {
        return Changes::default();
    }
    event
        .paths
        .iter()
        .fold(Changes::default(), |changes, path| {
            changes.union(changes_for_path(path, dir))
        })
}

fn changes_for_path(path: &Path, dir: &Path) -> Changes {
    let Ok(rel) = path.strip_prefix(dir) else {
        return Changes::default();
    };
    let parts: Vec<&std::ffi::OsStr> = rel
        .components()
        .map_while(|part| match part {
            Component::Normal(name) => Some(name),
            _ => None,
        })
        .collect();
    match parts.as_slice() {
        [name] if *name == CONFIG_FILE || *name == ICONS_FILE || *name == THEMES_DIR => {
            Changes::SETTINGS
        }
        [name] if *name == KEYMAP_FILE => Changes::KEYMAP,
        [themes, file] if *themes == THEMES_DIR => {
            if Path::new(file).extension().is_some_and(|ext| ext == "toml") {
                Changes::SETTINGS
            } else {
                Changes::default()
            }
        }
        _ => Changes::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_config_paths() {
        let dir = Path::new("cfg");
        let at = |rel: &str| changes_for_path(&dir.join(rel), dir);
        assert_eq!(at("config.toml"), Changes::SETTINGS);
        assert_eq!(at("keymap.toml"), Changes::KEYMAP);
        assert_eq!(at("themes"), Changes::SETTINGS);
        assert_eq!(at("themes/mine.toml"), Changes::SETTINGS);
        assert_eq!(at("themes/notes.txt"), Changes::default());
        assert_eq!(at(".config.toml.woofitor-tmp-1-2"), Changes::default());
        assert_eq!(at("languages.toml"), Changes::default());
        assert_eq!(at("grammars/rust/config.toml"), Changes::default());
        assert_eq!(
            changes_for_path(Path::new("elsewhere/config.toml"), dir),
            Changes::default()
        );
    }

    #[test]
    fn access_events_are_ignored_and_errors_reload_everything() {
        let dir = Path::new("cfg");
        let access = Event::new(EventKind::Access(notify::event::AccessKind::Any))
            .add_path(dir.join("config.toml"));
        assert_eq!(changes_for_event(&Ok(access), dir), Changes::default());

        let modify = Event::new(EventKind::Modify(notify::event::ModifyKind::Any))
            .add_path(dir.join("config.toml"))
            .add_path(dir.join("keymap.toml"));
        assert_eq!(changes_for_event(&Ok(modify), dir), Changes::ALL);

        let failed: notify::Result<Event> = Err(notify::Error::generic("lost events"));
        assert_eq!(changes_for_event(&failed, dir), Changes::ALL);
    }
}

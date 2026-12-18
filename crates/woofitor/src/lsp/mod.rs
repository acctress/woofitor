mod client;
mod convert;
mod position;
mod transport;

use futures::StreamExt;
use futures::channel::mpsc::{self, UnboundedSender};
use futures::channel::oneshot;
use gpui::{App, AppContext, Context, Entity, Global, SharedString, Subscription, Task};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::documents::DocumentEvent;
use crate::jobs::{GlobalJobs, JobState};
use crate::languages::{GlobalLanguages, ServerConfig};
use crate::plugins::GlobalPlugins;
use woofitor_core::ProviderId;

struct Running {
    language: SharedString,
    root: PathBuf,
    provider: ProviderId,
    stopped: Option<oneshot::Receiver<()>>,
}

pub struct LanguageServers {
    running: Vec<Running>,
    unavailable: HashSet<String>,
    exits: UnboundedSender<client::Exit>,
    _listen: Task<()>,
    _exited: Task<()>,
    _quit: Subscription,
}

struct GlobalLanguageServers {
    _servers: Entity<LanguageServers>,
}

impl Global for GlobalLanguageServers {}

pub fn init(cx: &mut App) {
    let servers = cx.new(LanguageServers::new);
    cx.set_global(GlobalLanguageServers { _servers: servers });
}

impl LanguageServers {
    fn new(cx: &mut Context<Self>) -> Self {
        let plugins = cx.global::<GlobalPlugins>().0.clone();
        let mut events = plugins.update(cx, |plugins, _| plugins.observe());
        let _listen = cx.spawn(async move |this, cx| {
            while let Some(event) = events.next().await {
                if this
                    .update(cx, |this, cx| this.document_event(&event, cx))
                    .is_err()
                {
                    break;
                }
            }
        });
        let (exits, mut exited) = mpsc::unbounded::<client::Exit>();
        let _exited = cx.spawn(async move |this, cx| {
            while let Some(exit) = exited.next().await {
                if this.update(cx, |this, _| this.exited(exit)).is_err() {
                    break;
                }
            }
        });
        let _quit = cx.on_app_quit(|this, cx| {
            let stopped: Vec<oneshot::Receiver<()>> = this
                .running
                .iter_mut()
                .filter_map(|running| running.stopped.take())
                .collect();
            let plugins = cx.global::<GlobalPlugins>().0.clone();
            plugins.update(cx, |plugins, cx| plugins.close_all(cx));
            async move {
                futures::future::join_all(stopped).await;
            }
        });
        Self {
            running: Vec::new(),
            unavailable: HashSet::new(),
            exits,
            _listen,
            _exited,
            _quit,
        }
    }

    fn exited(&mut self, exit: client::Exit) {
        self.running
            .retain(|running| running.provider != exit.provider);
        if !exit.ready {
            self.unavailable.insert(exit.command);
        }
    }

    fn document_event(&mut self, event: &DocumentEvent, cx: &mut Context<Self>) {
        let DocumentEvent::Opened {
            path: Some(path),
            language: Some(language),
            ..
        } = event
        else {
            return;
        };
        let covered = self
            .running
            .iter()
            .any(|running| &running.language == language && path.starts_with(&running.root));
        if covered {
            return;
        }
        let Some(config) = cx
            .global::<GlobalLanguages>()
            .0
            .read(cx)
            .server_for(language)
        else {
            return;
        };
        if self.unavailable.contains(&config.command) {
            return;
        }
        let root = find_root(path, &config.roots);
        match self.start(language.clone(), root, config.clone(), cx) {
            Ok(running) => self.running.push(running),
            Err(reason) => {
                self.unavailable.insert(config.command.clone());
                let jobs = cx.global::<GlobalJobs>().0.clone();
                jobs.update(cx, |jobs, cx| {
                    let id = jobs.start(config.command.clone(), cx);
                    jobs.update(
                        id,
                        JobState::Failed(format!("{}: {reason}", config.command).into()),
                        cx,
                    );
                });
            }
        }
    }

    fn start(
        &mut self,
        language: SharedString,
        root: PathBuf,
        config: ServerConfig,
        cx: &mut Context<Self>,
    ) -> Result<Running, String> {
        let program = find_program(&config.command, std::env::var_os("PATH"), extensions())
            .ok_or("not found on PATH")?;
        let plugins = cx.global::<GlobalPlugins>().0.clone();
        let channels = plugins.update(cx, |plugins, cx| plugins.register(cx));
        let provider = channels.id;
        let (stopped_tx, stopped) = oneshot::channel();
        let spec = client::Spec {
            language_id: config.language_id.unwrap_or_else(|| language.to_string()),
            command: config.command,
            program,
            args: config.args,
            root: root.clone(),
            language: language.clone(),
        };
        if let Err(err) = client::start(spec, channels, self.exits.clone(), stopped_tx) {
            plugins.update(cx, |plugins, cx| plugins.unregister(provider, cx));
            return Err(err.to_string());
        }
        Ok(Running {
            language,
            root,
            provider,
            stopped: Some(stopped),
        })
    }
}

fn find_root(file: &Path, markers: &[String]) -> PathBuf {
    let start = file.parent().unwrap_or(file);
    let marked = |dir: &&Path| markers.iter().any(|marker| dir.join(marker).exists());
    let Some(repository) = start.ancestors().find(|dir| dir.join(".git").exists()) else {
        return start
            .ancestors()
            .find(marked)
            .unwrap_or(start)
            .to_path_buf();
    };
    start
        .ancestors()
        .take_while(|dir| dir.starts_with(repository))
        .filter(marked)
        .last()
        .unwrap_or(start)
        .to_path_buf()
}

fn extensions() -> Vec<String> {
    if cfg!(windows) {
        std::env::var("PATHEXT")
            .unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into())
            .split(';')
            .filter(|ext| !ext.is_empty())
            .map(str::to_owned)
            .collect()
    } else {
        Vec::new()
    }
}

fn find_program(
    command: &str,
    path: Option<std::ffi::OsString>,
    extensions: Vec<String>,
) -> Option<PathBuf> {
    let candidate = Path::new(command);
    if candidate.components().count() > 1 {
        return candidate.is_file().then(|| candidate.to_path_buf());
    }
    let has_extension = candidate.extension().is_some_and(|ext| {
        let ext = format!(".{}", ext.to_string_lossy());
        extensions
            .iter()
            .any(|known| known.eq_ignore_ascii_case(&ext))
    });
    let suffixes = if extensions.is_empty() || has_extension {
        vec![String::new()]
    } else {
        extensions
    };
    std::env::split_paths(&path?).find_map(|dir| {
        suffixes.iter().find_map(|suffix| {
            let file = dir.join(format!("{command}{suffix}"));
            file.is_file().then_some(file)
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(files: &[&str]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for file in files {
            let path = dir.path().join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "").unwrap();
        }
        dir
    }

    #[test]
    fn the_outermost_marker_inside_the_repository_wins() {
        let dir = tree(&[
            "repo/.git/HEAD",
            "repo/Cargo.toml",
            "repo/crates/a/Cargo.toml",
            "repo/crates/a/src/main.rs",
        ]);
        let file = dir.path().join("repo/crates/a/src/main.rs");
        let root = find_root(&file, &["Cargo.toml".into()]);
        assert_eq!(root, dir.path().join("repo"));
    }

    #[test]
    fn markers_outside_the_repository_are_ignored() {
        let dir = tree(&["Cargo.toml", "repo/.git/HEAD", "repo/src/main.rs"]);
        let file = dir.path().join("repo/src/main.rs");
        assert_eq!(
            find_root(&file, &["Cargo.toml".into()]),
            dir.path().join("repo/src")
        );
    }

    #[test]
    fn outside_a_repository_the_nearest_marker_wins() {
        let dir = tree(&["Cargo.toml", "app/Cargo.toml", "app/src/main.rs"]);
        let file = dir.path().join("app/src/main.rs");
        assert_eq!(
            find_root(&file, &["Cargo.toml".into()]),
            dir.path().join("app")
        );
    }

    #[test]
    fn without_markers_the_files_folder_is_the_root() {
        let dir = tree(&["notes/a.toml"]);
        let file = dir.path().join("notes/a.toml");
        assert_eq!(find_root(&file, &[]), dir.path().join("notes"));
    }

    #[test]
    fn programs_are_found_on_the_given_path() {
        let name = if cfg!(windows) { "tool.cmd" } else { "tool" };
        let dir = tree(&[name]);
        let found = find_program(
            "tool",
            Some(dir.path().as_os_str().to_owned()),
            extensions(),
        )
        .unwrap();
        assert!(found.is_file());
        assert_eq!(found.parent(), Some(dir.path()));
        assert_eq!(
            find_program(
                "missing-tool",
                Some(dir.path().as_os_str().to_owned()),
                extensions()
            ),
            None
        );
    }

    #[test]
    fn commands_that_already_name_their_extension_are_found_as_written() {
        let dir = tree(&["tool.exe", "other.EXE"]);
        let path = || Some(dir.path().as_os_str().to_owned());
        let windows = || vec![".COM".to_string(), ".EXE".to_string()];
        assert_eq!(
            find_program("tool.exe", path(), windows()),
            Some(dir.path().join("tool.exe"))
        );
        assert_eq!(
            find_program("other", path(), windows()).map(|found| found.is_file()),
            Some(true)
        );
        assert_eq!(
            find_program("tool.exe", path(), Vec::new()),
            Some(dir.path().join("tool.exe"))
        );
    }
}

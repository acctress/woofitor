use gpui::{
    App, AppContext, Context, Entity, Focusable, PathPromptOptions, PromptLevel, Subscription,
    Window, actions,
};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use woofitor_core::{Document, DocumentError, ProviderId};

use super::Workspace;
use crate::documents::{DocumentEvent, PathChanged};
use crate::editor::EditorView;
use crate::languages::GlobalLanguages;
use crate::plugins::{GlobalPlugins, PluginEvent, Plugins};
use crate::project::Project;

actions!(
    workspace,
    [NewFile, Open, OpenFolder, CloseTab, NextTab, PrevTab]
);

pub(super) struct Tab {
    pub editor: Entity<EditorView>,
    _changed: Subscription,
    _events: Subscription,
    _moved: Subscription,
}

impl Workspace {
    pub fn new_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.add_tab(Document::new(), window, cx);
    }

    pub fn open(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let path = std::path::absolute(&path).unwrap_or(path);
        if self.activate_path(&path, window, cx) {
            return;
        }

        let load = cx.background_spawn(async move { load(path) });
        cx.spawn_in(window, async move |this, cx| {
            let result = load.await;
            this.update_in(cx, |this, window, cx| match result {
                Ok(document) => {
                    if !document
                        .path()
                        .is_some_and(|p| this.activate_path(p, window, cx))
                    {
                        this.add_tab(document, window, cx);
                    }
                }
                Err((path, err)) => eprintln!("woofitor: can't open {}: {err}", path.display()),
            })
            .ok();
        })
        .detach();
    }

    pub fn open_folder(&mut self, root: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let root = std::path::absolute(&root).unwrap_or(root);
        if self
            .project
            .as_ref()
            .is_some_and(|project| project.read(cx).root() == root)
        {
            return;
        }
        let project = cx.new(|cx| Project::new(root, cx));
        window.set_window_title(&format!("woofitor - {}", project.read(cx).name()));
        self.project = Some(project);
        cx.notify();
    }

    pub fn open_path(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let probe = path.clone();
        let is_dir = cx.background_spawn(async move { probe.is_dir() });
        cx.spawn_in(window, async move |this, cx| {
            let is_dir = is_dir.await;
            this.update_in(cx, |this, window, cx| {
                if is_dir {
                    this.open_folder(path, window, cx);
                } else {
                    this.open(path, window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn activate(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.active = index;
        let editor = self.tabs[index].editor.clone();
        window.focus(&editor.focus_handle(cx), cx);
        self.status_bar
            .update(cx, |bar, cx| bar.set_editor(Some(editor), cx));
        cx.notify();
    }

    pub(super) fn close_tab(
        &mut self,
        editor: Entity<EditorView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (dirty, name) = {
            let document = editor.read(cx).document();
            (document.is_dirty(), document.name())
        };
        if !dirty {
            self.remove_tab(&editor, window, cx);
            return;
        }

        let answer = window.prompt(
            PromptLevel::Warning,
            &format!("Save changes to {name}?"),
            Some("Your changes will be lost if you don't save them."),
            &["Save", "Don't Save", "Cancel"],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let close = match answer.await {
                Ok(0) => match editor.update_in(cx, |e, window, cx| e.save_document(window, cx)) {
                    Ok(save) => save.await,
                    Err(_) => false,
                },
                Ok(1) => true,
                _ => false,
            };
            if close {
                this.update_in(cx, |this, window, cx| this.remove_tab(&editor, window, cx))
                    .ok();
            }
        })
        .detach();
    }

    pub fn request_window_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let dirty: Vec<_> = self
            .tabs
            .iter()
            .map(|tab| tab.editor.clone())
            .filter(|editor| editor.read(cx).document().is_dirty())
            .collect();
        let message = match dirty.as_slice() {
            [] => return true,
            [one] => format!("Save changes to {}?", one.read(cx).document().name()),
            many => format!("Save changes to {} files?", many.len()),
        };

        let answer = window.prompt(
            PromptLevel::Warning,
            &message,
            Some("Your changes will be lost if you don't save them."),
            &["Save All", "Don't Save", "Cancel"],
            cx,
        );
        cx.spawn_in(window, async move |_, cx| {
            let close = match answer.await {
                Ok(0) => {
                    let mut saved_all = true;
                    for editor in dirty {
                        saved_all = match editor
                            .update_in(cx, |e, window, cx| e.save_document(window, cx))
                        {
                            Ok(save) => save.await,
                            Err(_) => false,
                        };
                        if !saved_all {
                            break;
                        }
                    }
                    saved_all
                }
                Ok(1) => true,
                _ => false,
            };
            if close {
                cx.update(|window, _| window.remove_window()).ok();
            }
        })
        .detach();
        false
    }

    pub(super) fn new_file_action(
        &mut self,
        _: &NewFile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.new_file(window, cx);
    }

    pub(super) fn open_action(&mut self, _: &Open, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            this.update_in(cx, |this, window, cx| {
                for path in paths {
                    this.open(path, window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn open_folder_action(
        &mut self,
        _: &OpenFolder,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(root) = paths.into_iter().next() else {
                return;
            };
            this.update_in(cx, |this, window, cx| this.open_folder(root, window, cx))
                .ok();
        })
        .detach();
    }

    pub(super) fn close_tab_action(
        &mut self,
        _: &CloseTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(tab) = self.tabs.get(self.active) {
            self.close_tab(tab.editor.clone(), window, cx);
        }
    }

    pub(super) fn next_tab(&mut self, _: &NextTab, window: &mut Window, cx: &mut Context<Self>) {
        if !self.tabs.is_empty() {
            self.activate((self.active + 1) % self.tabs.len(), window, cx);
        }
    }

    pub(super) fn prev_tab(&mut self, _: &PrevTab, window: &mut Window, cx: &mut Context<Self>) {
        if !self.tabs.is_empty() {
            let len = self.tabs.len();
            self.activate((self.active + len - 1) % len, window, cx);
        }
    }

    fn add_tab(&mut self, document: Document, window: &mut Window, cx: &mut Context<Self>) {
        let editor = cx.new(|cx| EditorView::new(document, cx));
        editor.update(cx, |editor, cx| editor.detect_language(cx));
        let _changed = cx.observe(&editor, |_, _, cx| cx.notify());
        let _events = cx.subscribe(&editor, |_, _, event: &DocumentEvent, cx| {
            let plugins = cx.global::<GlobalPlugins>().0.clone();
            plugins.update(cx, |plugins, cx| plugins.broadcast(event.clone(), cx));
        });
        let _moved = cx.subscribe(&editor, |_, editor, _: &PathChanged, cx| {
            let plugins = cx.global::<GlobalPlugins>().0.clone();
            let id = editor.read(cx).id();
            plugins.update(cx, |plugins, cx| {
                plugins.broadcast(DocumentEvent::Closed { id }, cx)
            });
            announce(&editor, &plugins, cx);
        });

        let plugins = cx.global::<GlobalPlugins>().0.clone();
        announce(&editor, &plugins, cx);
        if let Some(path) = editor.read(cx).document().path().map(Path::to_path_buf) {
            let published = plugins.read(cx).published_for(&path);
            editor.update(cx, |editor, cx| {
                for (provider, items) in published {
                    editor.set_diagnostics(provider, None, items, cx);
                }
            });
        }

        self.tabs.push(Tab {
            editor,
            _changed,
            _events,
            _moved,
        });
        self.activate(self.tabs.len() - 1, window, cx);
    }

    pub(super) fn plugin_event(
        &mut self,
        plugins: Entity<Plugins>,
        event: &PluginEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            PluginEvent::ProviderAdded(provider) => {
                for tab in &self.tabs {
                    tab.editor.update(cx, |editor, _| editor.track(*provider));
                    let opened = opened_event(&tab.editor, cx);
                    plugins.update(cx, |plugins, cx| plugins.send_to(*provider, opened, cx));
                }
            }
            PluginEvent::ProviderRemoved(provider) => {
                for tab in &self.tabs {
                    tab.editor
                        .update(cx, |editor, cx| editor.untrack(*provider, cx));
                }
            }
            PluginEvent::Untracked { provider, document } => {
                let target = self
                    .tabs
                    .iter()
                    .find(|tab| tab.editor.read(cx).id() == *document);
                if let Some(tab) = target {
                    tab.editor
                        .update(cx, |editor, cx| editor.untrack(*provider, cx));
                }
            }
            PluginEvent::Diagnostics {
                provider,
                path,
                revision,
                items,
            } => {
                let target = self
                    .tabs
                    .iter()
                    .find(|tab| tab.editor.read(cx).document().path() == Some(path.as_path()));
                if let Some(tab) = target {
                    tab.editor.update(cx, |editor, cx| {
                        editor.set_diagnostics(*provider, *revision, items.clone(), cx)
                    });
                }
            }
        }
    }

    fn activate_path(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let found = self
            .tabs
            .iter()
            .position(|tab| tab.editor.read(cx).document().path() == Some(path));
        if let Some(index) = found {
            self.activate(index, window, cx);
        }
        found.is_some()
    }

    fn remove_tab(
        &mut self,
        editor: &Entity<EditorView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.tabs.iter().position(|tab| &tab.editor == editor) else {
            return;
        };
        let closed = DocumentEvent::Closed {
            id: editor.read(cx).id(),
        };
        let plugins = cx.global::<GlobalPlugins>().0.clone();
        plugins.update(cx, |plugins, cx| plugins.broadcast(closed, cx));
        self.tabs.remove(index);

        if self.tabs.is_empty() {
            self.active = 0;
            self.status_bar
                .update(cx, |bar, cx| bar.set_editor(None, cx));
            window.focus(&self.focus_handle, cx);
            cx.notify();
            return;
        }

        let active = if index < self.active || self.active >= self.tabs.len() {
            self.active - 1
        } else {
            self.active
        };
        self.activate(active, window, cx);
    }
}

fn announce(editor: &Entity<EditorView>, plugins: &Entity<Plugins>, cx: &mut App) {
    let providers: Vec<ProviderId> = plugins.read(cx).providers().collect();
    editor.update(cx, |editor, _| {
        for provider in providers {
            editor.track(provider);
        }
    });
    let opened = opened_event(editor, cx);
    plugins.update(cx, |plugins, cx| plugins.broadcast(opened, cx));
}

fn opened_event(editor: &Entity<EditorView>, cx: &App) -> DocumentEvent {
    let editor = editor.read(cx);
    let language = editor
        .document()
        .path()
        .and_then(|path| cx.global::<GlobalLanguages>().0.read(cx).for_path(path));
    editor.opened_event(language)
}

fn load(path: PathBuf) -> Result<Document, (PathBuf, DocumentError)> {
    match Document::open(&path) {
        Ok(document) => Ok(document),
        Err(DocumentError::Io(err)) if err.kind() == ErrorKind::NotFound => {
            Ok(Document::with_path(path))
        }
        Err(err) => Err((path, err)),
    }
}

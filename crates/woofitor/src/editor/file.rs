use gpui::{AppContext, Context, Task, Window};
use std::path::{Path, PathBuf};

use super::EditorView;
use super::actions::{Save, SaveAs};
use crate::documents::{DocumentEvent, PathChanged};

impl EditorView {
    pub(super) fn save(&mut self, _: &Save, window: &mut Window, cx: &mut Context<Self>) {
        self.save_document(window, cx).detach();
    }

    pub(super) fn save_as(&mut self, _: &SaveAs, window: &mut Window, cx: &mut Context<Self>) {
        self.save_as_dialog(window, cx).detach();
    }

    pub fn save_document(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Task<bool> {
        match self.document.path() {
            Some(path) => self.save_to(path.to_path_buf(), cx),
            None => self.save_as_dialog(window, cx),
        }
    }

    fn save_as_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Task<bool> {
        let dir = match self.document.path().and_then(Path::parent) {
            Some(dir) => dir.to_path_buf(),
            None => std::env::current_dir().unwrap_or_default(),
        };
        let chosen = cx.prompt_for_new_path(&dir, Some(&self.document.name()));

        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(path))) = chosen.await else {
                return false;
            };
            match this.update(cx, |this, cx| this.save_to(path, cx)) {
                Ok(save) => save.await,
                Err(_) => false,
            }
        })
    }

    fn save_to(&mut self, path: PathBuf, cx: &mut Context<Self>) -> Task<bool> {
        let snapshot = self.document.snapshot();
        let target = path.clone();
        let write = cx.background_spawn(async move { snapshot.write(target) });

        cx.spawn(async move |this, cx| match write.await {
            Ok(saved) => this
                .update(cx, |this, cx| {
                    let moved = this.document.path() != Some(path.as_path());
                    this.document.finish_save(saved);
                    this.detect_language(cx);
                    if moved {
                        cx.emit(PathChanged);
                    }
                    cx.emit(DocumentEvent::Saved { id: this.id });
                    cx.notify();
                })
                .is_ok(),
            Err(err) => {
                eprintln!("woofitor: can't save {}: {err}", path.display());
                false
            }
        })
    }
}

use gpui::{App, Context, Entity, SharedString, Subscription, WeakEntity, Window, actions};
use std::sync::Arc;

use woofitor_core::fuzzy::{FuzzyMatch, rank_paths};

use crate::picker::{Picker, PickerDelegate, PickerItem};
use crate::project::{Project, ProjectFile, ScanState};
use crate::workspace::Workspace;

actions!(quick_open, [Toggle]);

struct QuickOpen {
    project: Entity<Project>,
    files: Arc<[ProjectFile]>,
    workspace: WeakEntity<Workspace>,
    _scan: Subscription,
}

impl PickerDelegate for QuickOpen {
    fn rank(query: &str, items: &[PickerItem]) -> Vec<(usize, FuzzyMatch)> {
        rank_paths(query, items.iter().map(|item| item.label.as_ref()))
    }

    fn empty_text(&self, cx: &App) -> SharedString {
        match self.project.read(cx).state() {
            ScanState::Scanning if self.files.is_empty() => "Indexing…".into(),
            ScanState::Failed(reason) => format!("Couldn't index folder: {reason}").into(),
            _ => "No matches".into(),
        }
    }

    fn confirm(&mut self, index: usize, window: &mut Window, cx: &mut App) {
        let path = self.project.read(cx).root().join(&self.files[index].rel);
        self.workspace
            .update(cx, |workspace, cx| workspace.open(path, window, cx))
            .ok();
    }
}

pub fn toggle(
    workspace: &mut Workspace,
    project: Entity<Project>,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    if workspace.has_modal::<Picker<QuickOpen>>() {
        workspace.dismiss_modal(window, cx);
        return;
    }
    workspace.dismiss_modal(window, cx);

    let handle = cx.weak_entity();
    workspace.toggle_modal(window, cx, |window, cx| {
        let files = project.read(cx).files();
        let items = items_for(&files);
        let _scan = cx.observe_in(
            &project,
            window,
            |picker: &mut Picker<QuickOpen>, project, window, cx| {
                let files = project.read(cx).files();
                let items = items_for(&files);
                picker.set_items(items, move |delegate| delegate.files = files, window, cx);
            },
        );
        Picker::new(
            QuickOpen {
                project,
                files,
                workspace: handle,
                _scan,
            },
            items,
            0,
            window,
            cx,
        )
    });
}

fn items_for(files: &[ProjectFile]) -> Vec<PickerItem> {
    files
        .iter()
        .map(|file| PickerItem {
            label: file.label.clone(),
            detail: None,
        })
        .collect()
}

use futures::StreamExt;
use futures::channel::mpsc::{self, UnboundedSender};
use gpui::{AppContext, AsyncApp, Context, SharedString, Subscription, Task, WeakEntity};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::HashSet;
use std::ops::ControlFlow;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use woofitor_core::files::{self, Entry, EntryKind, ScanError};

use crate::jobs::{GlobalJobs, JobId, JobState};

pub(crate) const SETTLE: Duration = Duration::from_millis(100);
const RULE_FILES: &[&str] = &[".gitignore", ".ignore"];

type WatchEvent = notify::Result<Event>;

pub struct ProjectFile {
    pub rel: PathBuf,
    pub label: SharedString,
}

pub enum ScanState {
    Scanning,
    Ready,
    Failed(SharedString),
}

#[derive(Default)]
struct Listing {
    files: Vec<ProjectFile>,
    file_set: HashSet<PathBuf>,
    dirs: HashSet<PathBuf>,
}

impl Listing {
    fn new() -> Self {
        let mut listing = Self::default();
        listing.dirs.insert(PathBuf::new());
        listing
    }

    fn extend(&mut self, batch: Vec<Entry>) {
        for entry in batch {
            match entry.kind {
                EntryKind::Dir => {
                    self.dirs.insert(entry.rel);
                }
                EntryKind::File => {
                    self.file_set.insert(entry.rel.clone());
                    self.files.push(ProjectFile {
                        label: label(&entry.rel),
                        rel: entry.rel,
                    });
                }
            }
        }
    }

    fn kind_of(&self, rel: &Path) -> Option<EntryKind> {
        if self.file_set.contains(rel) {
            Some(EntryKind::File)
        } else if self.dirs.contains(rel) {
            Some(EntryKind::Dir)
        } else {
            None
        }
    }

    fn touches(&self, rel: &Path) -> bool {
        self.kind_of(rel).is_some() || rel.parent().is_some_and(|p| self.dirs.contains(p))
    }
}

pub struct Project {
    root: PathBuf,
    name: SharedString,
    files: Arc<[ProjectFile]>,
    current: Listing,
    next: Listing,
    ignored: HashSet<PathBuf>,
    awaiting: Vec<PathBuf>,
    stale: bool,
    state: ScanState,
    scan_job: Option<JobId>,
    scan: Task<()>,
    watcher: Option<RecommendedWatcher>,
    _watch: Task<()>,
    _release: Subscription,
}

impl Project {
    pub fn new(root: PathBuf, cx: &mut Context<Self>) -> Self {
        let name: SharedString = root
            .file_name()
            .unwrap_or(root.as_os_str())
            .to_string_lossy()
            .into_owned()
            .into();
        let watch_root = root.clone();
        let _watch = cx.spawn(async move |this, cx| watch(this, watch_root, cx).await);
        let _release = cx.on_release(|this, cx| {
            if let Some(job) = this.scan_job.take() {
                let jobs = cx.global::<GlobalJobs>().0.clone();
                jobs.update(cx, |jobs, cx| jobs.dismiss(job, cx));
            }
        });

        Self {
            root,
            name,
            files: Arc::from([]),
            current: Listing::new(),
            next: Listing::new(),
            ignored: HashSet::new(),
            awaiting: Vec::new(),
            stale: false,
            state: ScanState::Scanning,
            scan_job: None,
            scan: Task::ready(()),
            watcher: None,
            _watch,
            _release,
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn name(&self) -> SharedString {
        self.name.clone()
    }

    pub fn files(&self) -> Arc<[ProjectFile]> {
        self.files.clone()
    }

    pub fn state(&self) -> &ScanState {
        &self.state
    }

    fn rescan(&mut self, cx: &mut Context<Self>) {
        let jobs = cx.global::<GlobalJobs>().0.clone();
        let title = format!("Indexing {}", self.name);
        let job = jobs.update(cx, |jobs, cx| {
            if let Some(old) = self.scan_job.take() {
                jobs.dismiss(old, cx);
            }
            jobs.start(title, cx)
        });
        self.scan_job = Some(job);
        self.state = ScanState::Scanning;
        self.stale = false;
        self.next = Listing::new();

        let root = self.root.clone();
        let (tx, mut rx) = mpsc::unbounded::<Vec<Entry>>();
        let walk = cx.background_spawn(async move {
            files::scan(&root, |batch| match tx.unbounded_send(batch) {
                Ok(()) => ControlFlow::Continue(()),
                Err(_) => ControlFlow::Break(()),
            })
        });

        self.scan = cx.spawn(async move |this, cx| {
            while let Some(batch) = rx.next().await {
                if this.update(cx, |p, _| p.next.extend(batch)).is_err() {
                    return;
                }
            }
            let result = walk.await;
            this.update(cx, |p, cx| p.finish_scan(result, job, cx)).ok();
        });
        cx.notify();
    }

    fn finish_scan(&mut self, result: Result<(), ScanError>, job: JobId, cx: &mut Context<Self>) {
        let jobs = cx.global::<GlobalJobs>().0.clone();
        self.scan_job = None;
        let next = std::mem::replace(&mut self.next, Listing::new());

        match result {
            Ok(()) => {
                let Listing {
                    files,
                    file_set,
                    dirs,
                } = next;
                self.files = files.into();
                self.current = Listing {
                    files: Vec::new(),
                    file_set,
                    dirs,
                };
                for rel in std::mem::take(&mut self.awaiting) {
                    if self.current.kind_of(&rel).is_none() {
                        self.ignored.insert(rel);
                    }
                }
                self.state = ScanState::Ready;
                jobs.update(cx, |jobs, cx| jobs.update(job, JobState::Done, cx));
                if self.stale {
                    self.rescan(cx);
                }
            }
            Err(err) => {
                let reason = SharedString::from(err.to_string());
                self.state = ScanState::Failed(reason.clone());
                jobs.update(cx, |jobs, cx| {
                    jobs.update(job, JobState::Failed(reason), cx)
                });
            }
        }
        cx.notify();
    }

    fn triage(&mut self, events: Vec<WatchEvent>, cx: &mut Context<Self>) -> Vec<PathBuf> {
        let mut candidates = HashSet::new();
        let mut full = false;

        for event in events {
            let Ok(event) = event else {
                full = true;
                continue;
            };
            if matches!(event.kind, EventKind::Access(_)) {
                continue;
            }
            for path in event.paths {
                let Ok(rel) = path.strip_prefix(&self.root) else {
                    continue;
                };
                if rel.components().next() == Some(Component::Normal(".git".as_ref())) {
                    continue;
                }
                let tracked = self.current.touches(rel)
                    || (matches!(self.state, ScanState::Scanning) && self.next.touches(rel));
                if !tracked {
                    continue;
                }
                if rel
                    .file_name()
                    .is_some_and(|name| RULE_FILES.iter().any(|rule| name == *rule))
                {
                    full = true;
                }
                candidates.insert(rel.to_path_buf());
            }
        }

        if full {
            self.ignored.clear();
            self.request_rescan(cx);
            return Vec::new();
        }
        if matches!(self.state, ScanState::Scanning) {
            self.stale |= !candidates.is_empty();
            return Vec::new();
        }
        candidates.into_iter().collect()
    }

    fn reconcile(&mut self, observed: Vec<(PathBuf, Option<EntryKind>)>, cx: &mut Context<Self>) {
        let changed: Vec<PathBuf> = observed
            .into_iter()
            .filter(|(rel, kind)| {
                let known = self.current.kind_of(rel);
                *kind != known && !(known.is_none() && self.ignored.contains(rel))
            })
            .map(|(rel, _)| rel)
            .collect();
        if changed.is_empty() {
            return;
        }
        for rel in &changed {
            self.ignored.remove(rel);
        }
        self.awaiting.extend(changed);
        self.request_rescan(cx);
    }

    fn request_rescan(&mut self, cx: &mut Context<Self>) {
        if matches!(self.state, ScanState::Scanning) {
            self.stale = true;
        } else {
            self.rescan(cx);
        }
    }
}

async fn watch(this: WeakEntity<Project>, root: PathBuf, cx: &mut AsyncApp) {
    let (tx, mut rx) = mpsc::unbounded::<WatchEvent>();
    let started = {
        let root = root.clone();
        cx.background_executor()
            .spawn(async move { start_watcher(&root, tx) })
            .await
    };

    let started = this.update(cx, |p, cx| {
        match started {
            Ok(watcher) => p.watcher = Some(watcher),
            Err(err) => {
                let jobs = cx.global::<GlobalJobs>().0.clone();
                let reason = SharedString::from(err.to_string());
                let title = format!("Watching {}", p.name);
                jobs.update(cx, |jobs, cx| {
                    let id = jobs.start(title, cx);
                    jobs.update(id, JobState::Failed(reason), cx);
                });
            }
        }
        p.rescan(cx);
        p.watcher.is_some()
    });

    if !matches!(started, Ok(true)) {
        return;
    }

    while let Some(first) = rx.next().await {
        let mut events = vec![first];
        cx.background_executor().timer(SETTLE).await;
        while let Ok(event) = rx.try_recv() {
            events.push(event);
        }

        let Ok(candidates) = this.update(cx, |p, cx| p.triage(events, cx)) else {
            return;
        };
        if candidates.is_empty() {
            continue;
        }

        let root = root.clone();
        let observed = cx
            .background_executor()
            .spawn(async move {
                candidates
                    .into_iter()
                    .map(|rel| {
                        let kind =
                            std::fs::symlink_metadata(root.join(&rel))
                                .ok()
                                .and_then(|meta| {
                                    if meta.is_dir() {
                                        Some(EntryKind::Dir)
                                    } else if meta.is_file() {
                                        Some(EntryKind::File)
                                    } else {
                                        None
                                    }
                                });
                        (rel, kind)
                    })
                    .collect::<Vec<_>>()
            })
            .await;

        if this.update(cx, |p, cx| p.reconcile(observed, cx)).is_err() {
            return;
        }
    }
}

fn start_watcher(
    root: &Path,
    events: UnboundedSender<WatchEvent>,
) -> notify::Result<RecommendedWatcher> {
    let mut watcher = notify::recommended_watcher(events)?;
    watcher.watch(root, RecursiveMode::Recursive)?;
    Ok(watcher)
}

fn label(rel: &Path) -> SharedString {
    rel.components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
        .into()
}

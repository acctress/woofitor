use futures::StreamExt;
use futures::channel::mpsc::{self, UnboundedReceiver, UnboundedSender};
use futures::channel::oneshot;
use gpui::{Context, Entity, EventEmitter, Global, SharedString, Task};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use woofitor_core::{Diagnostic, ProviderId};

use crate::documents::{DocumentEvent, DocumentId};
use crate::jobs::{GlobalJobs, JobId, JobState};
use crate::queries::{Answer, Capabilities, Query};

pub enum HostRequest {
    PublishDiagnostics {
        path: PathBuf,
        revision: Option<u64>,
        items: Vec<Diagnostic>,
    },
    Job {
        key: u64,
        title: SharedString,
        state: JobState,
    },
    Untrack {
        document: DocumentId,
    },
    Capabilities(Capabilities),
    Stopped,
}

pub enum Inbound {
    Document(Arc<DocumentEvent>),
    Query {
        query: Query,
        reply: oneshot::Sender<Answer>,
    },
}

pub enum PluginEvent {
    ProviderAdded(ProviderId),
    ProviderRemoved(ProviderId),
    Untracked {
        provider: ProviderId,
        document: DocumentId,
    },
    Diagnostics {
        provider: ProviderId,
        path: PathBuf,
        revision: Option<u64>,
        items: Vec<Diagnostic>,
    },
}

pub struct ProviderChannels {
    pub id: ProviderId,
    pub events: UnboundedReceiver<Inbound>,
    pub requests: UnboundedSender<(ProviderId, HostRequest)>,
}

pub struct Plugins {
    next: u32,
    inboxes: BTreeMap<ProviderId, UnboundedSender<Inbound>>,
    capabilities: BTreeMap<ProviderId, Capabilities>,
    observers: Vec<UnboundedSender<Arc<DocumentEvent>>>,
    requests: UnboundedSender<(ProviderId, HostRequest)>,
    published: Published,
    jobs: HashMap<(ProviderId, u64), JobId>,
    _drain: Task<()>,
}

pub struct GlobalPlugins(pub Entity<Plugins>);

impl Global for GlobalPlugins {}

impl EventEmitter<PluginEvent> for Plugins {}

impl Plugins {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let (requests, mut received) = mpsc::unbounded::<(ProviderId, HostRequest)>();
        let _drain = cx.spawn(async move |this, cx| {
            while let Some((provider, request)) = received.next().await {
                if this
                    .update(cx, |this, cx| this.handle(provider, request, cx))
                    .is_err()
                {
                    break;
                }
            }
        });
        Self {
            next: ProviderId::SYNTAX.0 + 1,
            inboxes: BTreeMap::new(),
            capabilities: BTreeMap::new(),
            observers: Vec::new(),
            requests,
            published: Published::default(),
            jobs: HashMap::new(),
            _drain,
        }
    }

    pub fn register(&mut self, cx: &mut Context<Self>) -> ProviderChannels {
        let id = ProviderId(self.next);
        self.next += 1;
        let (inbox, events) = mpsc::unbounded();
        self.inboxes.insert(id, inbox);
        cx.emit(PluginEvent::ProviderAdded(id));
        ProviderChannels {
            id,
            events,
            requests: self.requests.clone(),
        }
    }

    pub fn observe(&mut self) -> UnboundedReceiver<Arc<DocumentEvent>> {
        let (observer, events) = mpsc::unbounded();
        self.observers.push(observer);
        events
    }

    pub fn providers(&self) -> impl Iterator<Item = ProviderId> + '_ {
        self.inboxes.keys().copied()
    }

    pub fn published_for(&self, path: &Path) -> Vec<(ProviderId, Vec<Diagnostic>)> {
        self.published.for_path(path)
    }

    pub fn broadcast(&mut self, event: DocumentEvent, cx: &mut Context<Self>) {
        let event = Arc::new(event);
        self.observers
            .retain(|observer| observer.unbounded_send(event.clone()).is_ok());
        let gone: Vec<ProviderId> = self
            .inboxes
            .iter()
            .filter(|(_, inbox)| {
                inbox
                    .unbounded_send(Inbound::Document(event.clone()))
                    .is_err()
            })
            .map(|(id, _)| *id)
            .collect();
        for id in gone {
            self.unregister(id, cx);
        }
    }

    pub fn send_to(&mut self, id: ProviderId, event: DocumentEvent, cx: &mut Context<Self>) {
        let Some(inbox) = self.inboxes.get(&id) else {
            return;
        };
        if inbox
            .unbounded_send(Inbound::Document(Arc::new(event)))
            .is_err()
        {
            self.unregister(id, cx);
        }
    }

    pub fn capabilities(&self, id: ProviderId) -> Option<&Capabilities> {
        self.capabilities.get(&id)
    }

    pub fn ask_each(
        &mut self,
        providers: impl IntoIterator<Item = ProviderId>,
        wants: impl Fn(&Capabilities) -> bool,
        query: impl Fn() -> Query,
        cx: &mut Context<Self>,
    ) -> Vec<(ProviderId, oneshot::Receiver<Answer>)> {
        let chosen: Vec<ProviderId> = providers
            .into_iter()
            .filter(|id| self.capabilities.get(id).is_some_and(&wants))
            .collect();
        chosen
            .into_iter()
            .filter_map(|id| Some((id, self.ask(id, query(), cx)?)))
            .collect()
    }

    pub fn ask(
        &mut self,
        id: ProviderId,
        query: Query,
        cx: &mut Context<Self>,
    ) -> Option<oneshot::Receiver<Answer>> {
        let inbox = self.inboxes.get(&id)?;
        let (reply, answer) = oneshot::channel();
        if inbox
            .unbounded_send(Inbound::Query { query, reply })
            .is_err()
        {
            self.unregister(id, cx);
            return None;
        }
        Some(answer)
    }

    pub fn close_all(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<ProviderId> = self.inboxes.keys().copied().collect();
        for id in ids {
            self.unregister(id, cx);
        }
    }

    pub fn unregister(&mut self, id: ProviderId, cx: &mut Context<Self>) {
        if self.inboxes.remove(&id).is_none() {
            return;
        }
        self.capabilities.remove(&id);
        self.published.forget(id);
        let jobs = cx.global::<GlobalJobs>().0.clone();
        let owned: Vec<(ProviderId, u64)> = self
            .jobs
            .keys()
            .filter(|(owner, _)| *owner == id)
            .copied()
            .collect();
        for key in owned {
            if let Some(job) = self.jobs.remove(&key) {
                jobs.update(cx, |jobs, cx| jobs.dismiss(job, cx));
            }
        }
        cx.emit(PluginEvent::ProviderRemoved(id));
    }

    fn handle(&mut self, provider: ProviderId, request: HostRequest, cx: &mut Context<Self>) {
        if !self.inboxes.contains_key(&provider) {
            return;
        }
        match request {
            HostRequest::PublishDiagnostics {
                path,
                revision,
                items,
            } => {
                self.published.store(provider, &path, &items);
                cx.emit(PluginEvent::Diagnostics {
                    provider,
                    path,
                    revision,
                    items,
                });
            }
            HostRequest::Job { key, title, state } => {
                let finished = matches!(state, JobState::Done | JobState::Failed(_));
                let jobs = cx.global::<GlobalJobs>().0.clone();
                let existing = self.jobs.get(&(provider, key)).copied();
                let id = jobs.update(cx, |jobs, cx| {
                    let id = existing.unwrap_or_else(|| jobs.start(title, cx));
                    jobs.update(id, state, cx);
                    id
                });
                if finished {
                    self.jobs.remove(&(provider, key));
                } else {
                    self.jobs.insert((provider, key), id);
                }
            }
            HostRequest::Untrack { document } => {
                cx.emit(PluginEvent::Untracked { provider, document });
            }
            HostRequest::Capabilities(capabilities) => {
                self.capabilities.insert(provider, capabilities);
            }
            HostRequest::Stopped => self.unregister(provider, cx),
        }
    }
}

#[derive(Default)]
struct Published(HashMap<PathBuf, BTreeMap<ProviderId, Vec<Diagnostic>>>);

impl Published {
    fn store(&mut self, provider: ProviderId, path: &Path, items: &[Diagnostic]) {
        if items.is_empty() {
            if let Some(by_provider) = self.0.get_mut(path) {
                by_provider.remove(&provider);
                if by_provider.is_empty() {
                    self.0.remove(path);
                }
            }
        } else {
            self.0
                .entry(path.to_path_buf())
                .or_default()
                .insert(provider, items.to_vec());
        }
    }

    fn for_path(&self, path: &Path) -> Vec<(ProviderId, Vec<Diagnostic>)> {
        self.0
            .get(path)
            .map(|by_provider| {
                by_provider
                    .iter()
                    .map(|(id, items)| (*id, items.clone()))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn forget(&mut self, provider: ProviderId) {
        self.0.retain(|_, by_provider| {
            by_provider.remove(&provider);
            !by_provider.is_empty()
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use woofitor_core::Severity;

    const A: ProviderId = ProviderId(1);
    const B: ProviderId = ProviderId(2);

    fn error(message: &str) -> Diagnostic {
        Diagnostic {
            range: 0..1,
            severity: Severity::Error,
            message: message.into(),
            source: None,
        }
    }

    fn messages(published: &Published, path: &str) -> Vec<(ProviderId, String)> {
        published
            .for_path(Path::new(path))
            .into_iter()
            .flat_map(|(id, items)| items.into_iter().map(move |d| (id, d.message)))
            .collect()
    }

    #[test]
    fn stores_per_provider_and_path() {
        let mut published = Published::default();
        published.store(A, Path::new("a.rs"), &[error("a1")]);
        published.store(B, Path::new("a.rs"), &[error("b1")]);
        published.store(A, Path::new("b.rs"), &[error("a2")]);
        assert_eq!(
            messages(&published, "a.rs"),
            [(A, "a1".to_string()), (B, "b1".to_string())]
        );
        assert_eq!(messages(&published, "b.rs"), [(A, "a2".to_string())]);
        assert!(messages(&published, "c.rs").is_empty());
    }

    #[test]
    fn a_new_publish_replaces_and_an_empty_one_removes() {
        let mut published = Published::default();
        published.store(A, Path::new("a.rs"), &[error("old")]);
        published.store(A, Path::new("a.rs"), &[error("new")]);
        assert_eq!(messages(&published, "a.rs"), [(A, "new".to_string())]);
        published.store(A, Path::new("a.rs"), &[]);
        assert!(published.0.is_empty());
    }

    #[test]
    fn forgetting_a_provider_keeps_the_others() {
        let mut published = Published::default();
        published.store(A, Path::new("a.rs"), &[error("a1")]);
        published.store(B, Path::new("a.rs"), &[error("b1")]);
        published.store(A, Path::new("b.rs"), &[error("a2")]);
        published.forget(A);
        assert_eq!(messages(&published, "a.rs"), [(B, "b1".to_string())]);
        assert!(!published.0.contains_key(Path::new("b.rs")));
    }
}

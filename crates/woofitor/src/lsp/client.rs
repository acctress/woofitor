use futures::channel::mpsc::{self, UnboundedReceiver, UnboundedSender};
use futures::channel::oneshot;
use futures::{StreamExt, stream};
use gpui::SharedString;
use lsp_types::notification::Cancel;
use lsp_types::notification::Exit as ExitNotification;
use lsp_types::notification::{
    DidChangeTextDocument, DidCloseTextDocument, DidOpenTextDocument, DidSaveTextDocument,
    Initialized, Notification, Progress as ProgressNotification, PublishDiagnostics,
};
use lsp_types::request::{
    Completion as CompletionRequest, HoverRequest, Initialize, RegisterCapability, Request,
    ResolveCompletionItem, Shutdown, UnregisterCapability, WorkDoneProgressCreate,
    WorkspaceConfiguration,
};
use lsp_types::{
    ClientCapabilities, ClientInfo, ConfigurationParams, DiagnosticSeverity,
    DidChangeTextDocumentParams, DidCloseTextDocumentParams, DidOpenTextDocumentParams,
    DidSaveTextDocumentParams, GeneralClientCapabilities, HoverProviderCapability,
    InitializeParams, InitializeResult, InitializedParams, MarkupKind, NumberOrString,
    PositionEncodingKind, ProgressParams, ProgressParamsValue,
    PublishDiagnosticsClientCapabilities, PublishDiagnosticsParams, TextDocumentClientCapabilities,
    TextDocumentIdentifier, TextDocumentItem, TextDocumentSyncCapability,
    TextDocumentSyncClientCapabilities, TextDocumentSyncKind, TextDocumentSyncSaveOptions, Uri,
    VersionedTextDocumentIdentifier, WindowClientCapabilities, WorkDoneProgress,
    WorkspaceClientCapabilities, WorkspaceFolder,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::io::{self, BufRead, BufReader, BufWriter};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use woofitor_core::{Buffer, Diagnostic, MAX_PENDING_REVISIONS, ProviderId, Severity};

use super::convert;
use super::position::{self, Encoding};
use super::transport::{read_message, write_message};
use crate::documents::{DocumentEvent, DocumentId};
use crate::jobs::{JobState, Progress};
use crate::plugins::{HostRequest, Inbound, ProviderChannels};
use crate::queries::{Answer, Capabilities, CompletionList, HoverInfo, Query, Resolved};

const STATUS_JOB: u64 = 0;
const METHOD_NOT_FOUND: i64 = -32601;
const INITIALIZE_TIMEOUT: Duration = Duration::from_secs(60);
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);
const STDERR_TAIL_LINES: usize = 8;

pub struct Spec {
    pub command: String,
    pub program: PathBuf,
    pub args: Vec<String>,
    pub root: PathBuf,
    pub language: SharedString,
    pub language_id: String,
}

pub struct Exit {
    pub provider: ProviderId,
    pub command: String,
    pub ready: bool,
}

pub fn start(
    spec: Spec,
    channels: ProviderChannels,
    exits: UnboundedSender<Exit>,
    stopped: oneshot::Sender<()>,
) -> io::Result<()> {
    let mut command = Command::new(&spec.program);
    command
        .args(&spec.args)
        .current_dir(&spec.root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut process = Process::new(command.spawn()?);
    let pipes = (
        process.child.stdin.take(),
        process.child.stdout.take(),
        process.child.stderr.take(),
    );
    let (Some(stdin), Some(stdout), Some(stderr)) = pipes else {
        return Err(io::Error::other("server pipes were not created"));
    };

    let name = spec.command.clone();
    let tail = process.tail.clone();
    process.stderr = Some(
        thread::Builder::new()
            .name(format!("{name} stderr"))
            .spawn(move || tail_loop(stderr, &tail))?,
    );

    let (incoming, received) = mpsc::unbounded();
    let reader = incoming.clone();
    thread::Builder::new()
        .name(format!("{name} reader"))
        .spawn(move || read_loop(stdout, reader))?;

    thread::Builder::new()
        .name(format!("{name} client"))
        .spawn(move || {
            let _stopped = stopped;
            let ProviderChannels {
                id,
                events,
                requests,
            } = channels;
            let command = spec.command.clone();
            let mut client = Client::new(spec, id, requests, BufWriter::new(stdin), incoming);
            let ready = futures::executor::block_on(client.run(events, received, &mut process));
            drop(process);
            exits
                .unbounded_send(Exit {
                    provider: id,
                    command,
                    ready,
                })
                .ok();
            client.host(HostRequest::Stopped);
        })
        .map(drop)
}

struct Process {
    child: Child,
    stderr: Option<JoinHandle<()>>,
    tail: Arc<Mutex<VecDeque<String>>>,
}

impl Process {
    fn new(child: Child) -> Self {
        Self {
            child,
            stderr: None,
            tail: Arc::default(),
        }
    }

    fn finish(&mut self) -> Vec<String> {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(stderr) = self.stderr.take() {
            let _ = stderr.join();
        }
        self.tail
            .lock()
            .map(|tail| tail.iter().cloned().collect())
            .unwrap_or_default()
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn tail_loop(stderr: ChildStderr, tail: &Mutex<VecDeque<String>>) {
    let mut reader = BufReader::new(stderr);
    let mut line = Vec::new();
    loop {
        line.clear();
        match reader.read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        let text = String::from_utf8_lossy(&line).trim_end().to_owned();
        if text.is_empty() {
            continue;
        }
        let Ok(mut tail) = tail.lock() else {
            return;
        };
        if tail.len() == STDERR_TAIL_LINES {
            tail.pop_front();
        }
        tail.push_back(text);
    }
}

enum Incoming {
    Message(Value),
    Closed(String),
    Deadline(u64),
}

fn read_loop(stdout: ChildStdout, incoming: UnboundedSender<Incoming>) {
    let mut reader = BufReader::new(stdout);
    loop {
        let next = match read_message(&mut reader) {
            Ok(Some(message)) => Incoming::Message(message),
            Ok(None) => Incoming::Closed("the server exited".into()),
            Err(err) => Incoming::Closed(err.to_string()),
        };
        let closed = matches!(next, Incoming::Closed(_));
        if incoming.unbounded_send(next).is_err() || closed {
            return;
        }
    }
}

enum Input {
    Host(Inbound),
    HostGone,
    Server(Incoming),
}

enum Phase {
    Initializing { request: i64 },
    Ready,
    ShuttingDown { request: i64 },
    Exiting,
}

enum Flow {
    Continue,
    Stop,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Hover,
    Completion,
    Resolve,
}

struct Pending {
    reply: oneshot::Sender<Answer>,
    document: DocumentId,
    revision: u64,
    kind: Kind,
}

struct LastList {
    id: u64,
    items: Vec<lsp_types::CompletionItem>,
}

struct Doc {
    uri: Uri,
    path: PathBuf,
    versions: VecDeque<(u64, Buffer)>,
}

impl Doc {
    fn latest(&self) -> Option<&(u64, Buffer)> {
        self.versions.back()
    }

    fn at(&self, version: u64) -> Option<&Buffer> {
        self.versions
            .iter()
            .find(|(at, _)| *at == version)
            .map(|(_, buffer)| buffer)
    }

    fn push(&mut self, version: u64, buffer: Buffer) {
        self.versions.push_back((version, buffer));
        while self.versions.len() as u64 > MAX_PENDING_REVISIONS {
            self.versions.pop_front();
        }
    }

    fn forget_before(&mut self, version: u64) {
        while self.versions.len() > 1 && self.versions.front().is_some_and(|(at, _)| *at < version)
        {
            self.versions.pop_front();
        }
    }
}

struct Client {
    spec: Spec,
    provider: ProviderId,
    requests: UnboundedSender<(ProviderId, HostRequest)>,
    stdin: BufWriter<ChildStdin>,
    timers: UnboundedSender<Incoming>,
    deadline: u64,
    next_request: i64,
    phase: Phase,
    ready: bool,
    waiting: Vec<Inbound>,
    pending: HashMap<i64, Pending>,
    lists: HashMap<DocumentId, LastList>,
    next_list: u64,
    encoding: Encoding,
    sync: TextDocumentSyncKind,
    save: Option<bool>,
    docs: HashMap<DocumentId, Doc>,
    progress: HashMap<String, (u64, SharedString)>,
    next_job: u64,
}

impl Client {
    fn new(
        spec: Spec,
        provider: ProviderId,
        requests: UnboundedSender<(ProviderId, HostRequest)>,
        stdin: BufWriter<ChildStdin>,
        timers: UnboundedSender<Incoming>,
    ) -> Self {
        Self {
            spec,
            provider,
            requests,
            stdin,
            timers,
            deadline: 0,
            next_request: 0,
            phase: Phase::Initializing { request: 0 },
            ready: false,
            waiting: Vec::new(),
            pending: HashMap::new(),
            lists: HashMap::new(),
            next_list: 1,
            encoding: Encoding::Utf16,
            sync: TextDocumentSyncKind::FULL,
            save: None,
            docs: HashMap::new(),
            progress: HashMap::new(),
            next_job: STATUS_JOB + 1,
        }
    }

    async fn run(
        &mut self,
        events: UnboundedReceiver<Inbound>,
        incoming: UnboundedReceiver<Incoming>,
        process: &mut Process,
    ) -> bool {
        self.job(
            STATUS_JOB,
            format!("{}: starting", self.spec.command),
            JobState::Running(Progress::Intermediate),
        );
        let host = events
            .map(Input::Host)
            .chain(stream::iter([Input::HostGone]));
        let mut inputs = stream::select(host, incoming.map(Input::Server));
        let outcome = match self.send_initialize() {
            Ok(()) => self.serve(&mut inputs).await,
            Err(err) => Err(format!("couldn't talk to it: {err}")),
        };
        if let Err(reason) = outcome {
            let tail = process.finish();
            let reason = if tail.is_empty() {
                reason
            } else {
                format!("{reason}\n{}", tail.join("\n"))
            };
            self.fail(reason);
        }
        self.ready
    }

    async fn serve(
        &mut self,
        inputs: &mut (impl futures::Stream<Item = Input> + Unpin),
    ) -> Result<(), String> {
        while let Some(input) = inputs.next().await {
            let flow = match input {
                Input::Host(inbound) if matches!(self.phase, Phase::Initializing { .. }) => {
                    self.waiting.push(inbound);
                    Flow::Continue
                }
                Input::Host(inbound) => {
                    self.inbound(inbound)?;
                    Flow::Continue
                }
                Input::HostGone => self.shut_down()?,
                Input::Server(Incoming::Message(message)) => {
                    self.server_message(message)?;
                    Flow::Continue
                }
                Input::Server(Incoming::Closed(reason)) => match self.phase {
                    Phase::ShuttingDown { .. } | Phase::Exiting => Flow::Stop,
                    Phase::Initializing { .. } | Phase::Ready => return Err(reason),
                },
                Input::Server(Incoming::Deadline(token)) => self.deadline_passed(token)?,
            };
            if let Flow::Stop = flow {
                return Ok(());
            }
        }
        Ok(())
    }

    fn arm(&mut self, after: Duration) -> Result<(), String> {
        self.deadline += 1;
        let token = self.deadline;
        let timers = self.timers.clone();
        thread::Builder::new()
            .name(format!("{} timer", self.spec.command))
            .spawn(move || {
                thread::sleep(after);
                timers.unbounded_send(Incoming::Deadline(token)).ok();
            })
            .map(drop)
            .map_err(|err| format!("couldn't start a timer: {err}"))
    }

    fn deadline_passed(&mut self, token: u64) -> Result<Flow, String> {
        if token != self.deadline {
            return Ok(Flow::Continue);
        }
        match self.phase {
            Phase::Initializing { .. } => Err(format!(
                "no reply to initialize within {} seconds",
                INITIALIZE_TIMEOUT.as_secs()
            )),
            Phase::Ready => Ok(Flow::Continue),
            Phase::ShuttingDown { .. } | Phase::Exiting => Ok(Flow::Stop),
        }
    }

    fn shut_down(&mut self) -> Result<Flow, String> {
        if !matches!(self.phase, Phase::Ready) {
            return Ok(Flow::Stop);
        }
        let request = self.next_request;
        self.next_request += 1;
        self.phase = Phase::ShuttingDown { request };
        self.send(json!({"jsonrpc": "2.0", "id": request, "method": Shutdown::METHOD}))?;
        self.arm(SHUTDOWN_TIMEOUT)?;
        Ok(Flow::Continue)
    }

    fn fail(&mut self, reason: String) {
        self.job(
            STATUS_JOB,
            self.spec.command.clone(),
            JobState::Failed(format!("{}: {reason}", self.spec.command).into()),
        );
    }

    fn job(&self, key: u64, title: impl Into<SharedString>, state: JobState) {
        self.host(HostRequest::Job {
            key,
            title: title.into(),
            state,
        });
    }

    fn host(&self, request: HostRequest) {
        self.requests.unbounded_send((self.provider, request)).ok();
    }

    fn send(&mut self, message: Value) -> Result<(), String> {
        write_message(&mut self.stdin, &message).map_err(|err| format!("write failed: {err}"))
    }

    fn notify<N: Notification>(&mut self, params: N::Params) -> Result<(), String>
    where
        N::Params: Serialize,
    {
        self.send(json!({"jsonrpc": "2.0", "method": N::METHOD, "params": params}))
    }

    fn respond(&mut self, id: Value, result: Value) -> Result<(), String> {
        self.send(json!({"jsonrpc": "2.0", "id": id, "result": result}))
    }

    #[allow(deprecated)]
    fn send_initialize(&mut self) -> Result<(), String> {
        let root = uri_for(&self.spec.root).ok_or("the workspace root is not a valid path")?;
        let params = InitializeParams {
            process_id: Some(std::process::id()),
            root_uri: Some(root.clone()),
            workspace_folders: Some(vec![WorkspaceFolder {
                uri: root,
                name: self
                    .spec
                    .root
                    .file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
            }]),
            client_info: Some(ClientInfo {
                name: "woofitor".into(),
                version: Some(env!("CARGO_PKG_VERSION").into()),
            }),
            capabilities: capabilities(),
            ..Default::default()
        };
        let request = self.next_request;
        self.next_request += 1;
        self.phase = Phase::Initializing { request };
        self.send(
            json!({"jsonrpc": "2.0", "id": request, "method": Initialize::METHOD, "params": params}),
        )?;
        self.arm(INITIALIZE_TIMEOUT)
    }

    fn initialized(&mut self, result: InitializeResult) -> Result<(), String> {
        let capabilities = result.capabilities;
        self.encoding = match capabilities.position_encoding {
            Some(kind) if kind == PositionEncodingKind::UTF8 => Encoding::Utf8,
            _ => Encoding::Utf16,
        };
        (self.sync, self.save) = match capabilities.text_document_sync {
            Some(TextDocumentSyncCapability::Kind(kind)) => (kind, Some(false)),
            Some(TextDocumentSyncCapability::Options(options)) => (
                options.change.unwrap_or(TextDocumentSyncKind::NONE),
                match options.save {
                    Some(TextDocumentSyncSaveOptions::Supported(true)) => Some(false),
                    Some(TextDocumentSyncSaveOptions::SaveOptions(save)) => {
                        Some(save.include_text.unwrap_or(false))
                    }
                    Some(TextDocumentSyncSaveOptions::Supported(false)) | None => None,
                },
            ),
            None => (TextDocumentSyncKind::NONE, None),
        };
        self.phase = Phase::Ready;
        self.ready = true;
        self.deadline += 1;
        self.notify::<Initialized>(InitializedParams {})?;
        self.job(STATUS_JOB, self.spec.command.clone(), JobState::Done);
        let completion = capabilities.completion_provider;
        self.host(HostRequest::Capabilities(Capabilities {
            hover: capabilities
                .hover_provider
                .is_some_and(|hover| !matches!(hover, HoverProviderCapability::Simple(false))),
            resolve: completion
                .as_ref()
                .and_then(|options| options.resolve_provider)
                .unwrap_or(false),
            completion: completion.map(|options| {
                options
                    .trigger_characters
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|trigger| {
                        let mut chars = trigger.chars();
                        chars.next().filter(|_| chars.next().is_none())
                    })
                    .collect()
            }),
        }));
        for inbound in std::mem::take(&mut self.waiting) {
            self.inbound(inbound)?;
        }
        Ok(())
    }

    fn inbound(&mut self, inbound: Inbound) -> Result<(), String> {
        match inbound {
            Inbound::Document(event) => self.document_event(&event),
            Inbound::Query { query, reply } => self.query(query, reply),
        }
    }

    fn request<R: Request>(&mut self, params: R::Params) -> Result<i64, String>
    where
        R::Params: Serialize,
    {
        let id = self.next_request;
        self.next_request += 1;
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": R::METHOD, "params": params}))?;
        Ok(id)
    }

    fn supersede(&mut self, document: DocumentId, kind: Kind) -> Result<(), String> {
        let stale: Vec<i64> = self
            .pending
            .iter()
            .filter(|(_, pending)| pending.document == document && pending.kind == kind)
            .map(|(id, _)| *id)
            .collect();
        for id in stale {
            self.pending.remove(&id);
            self.notify::<Cancel>(lsp_types::CancelParams {
                id: NumberOrString::Number(id as i32),
            })?;
        }
        Ok(())
    }

    fn query(&mut self, query: Query, reply: oneshot::Sender<Answer>) -> Result<(), String> {
        let document = query.document();
        let Some(doc) = self.docs.get(&document) else {
            let _ = reply.send(query.unanswered());
            return Ok(());
        };
        let uri = doc.uri.clone();
        let (kind, revision, id) = match &query {
            Query::Hover {
                revision, offset, ..
            } => {
                let Some(buffer) = doc.at(*revision) else {
                    let _ = reply.send(query.unanswered());
                    return Ok(());
                };
                let position = position::position(buffer, *offset, self.encoding);
                self.supersede(document, Kind::Hover)?;
                let id = self.request::<HoverRequest>(lsp_types::HoverParams {
                    text_document_position_params: lsp_types::TextDocumentPositionParams {
                        text_document: TextDocumentIdentifier { uri },
                        position,
                    },
                    work_done_progress_params: Default::default(),
                })?;
                (Kind::Hover, *revision, id)
            }
            Query::Completion {
                revision,
                offset,
                trigger,
                ..
            } => {
                let Some(buffer) = doc.at(*revision) else {
                    let _ = reply.send(query.unanswered());
                    return Ok(());
                };
                let position = position::position(buffer, *offset, self.encoding);
                self.supersede(document, Kind::Completion)?;
                let id = self.request::<CompletionRequest>(lsp_types::CompletionParams {
                    text_document_position: lsp_types::TextDocumentPositionParams {
                        text_document: TextDocumentIdentifier { uri },
                        position,
                    },
                    work_done_progress_params: Default::default(),
                    partial_result_params: Default::default(),
                    context: Some(lsp_types::CompletionContext {
                        trigger_kind: if trigger.is_some() {
                            lsp_types::CompletionTriggerKind::TRIGGER_CHARACTER
                        } else {
                            lsp_types::CompletionTriggerKind::INVOKED
                        },
                        trigger_character: trigger.map(String::from),
                    }),
                })?;
                (Kind::Completion, *revision, id)
            }
            Query::Resolve { list, index, .. } => {
                let item = self
                    .lists
                    .get(&document)
                    .filter(|last| last.id == *list)
                    .and_then(|last| last.items.get(*index))
                    .cloned();
                let Some(item) = item else {
                    let _ = reply.send(query.unanswered());
                    return Ok(());
                };
                self.supersede(document, Kind::Resolve)?;
                let id = self.request::<ResolveCompletionItem>(item)?;
                (Kind::Resolve, 0, id)
            }
        };
        self.pending.insert(
            id,
            Pending {
                reply,
                document,
                revision,
                kind,
            },
        );
        Ok(())
    }

    fn answer(&mut self, pending: Pending, message: &Value) {
        if pending.reply.is_canceled() {
            return;
        }
        let result = message.get("result");
        let encoding = self.encoding;
        let buffer = self
            .docs
            .get(&pending.document)
            .and_then(|doc| doc.at(pending.revision))
            .cloned();
        let answer = match pending.kind {
            Kind::Hover => Answer::Hover(
                parse::<Option<lsp_types::Hover>>(result)
                    .flatten()
                    .zip(buffer)
                    .map(|(hover, buffer)| HoverInfo {
                        range: hover
                            .range
                            .map(|range| position::range(&buffer, range, encoding)),
                        markdown: convert::hover_markdown(hover.contents),
                    })
                    .filter(|info| !info.markdown.trim().is_empty()),
            ),
            Kind::Completion => {
                let (incomplete, items) =
                    match parse::<Option<lsp_types::CompletionResponse>>(result).flatten() {
                        Some(lsp_types::CompletionResponse::Array(items)) => (false, items),
                        Some(lsp_types::CompletionResponse::List(list)) => {
                            (list.is_incomplete, list.items)
                        }
                        None => (false, Vec::new()),
                    };
                let id = self.next_list;
                self.next_list += 1;
                let converted = match &buffer {
                    Some(buffer) => items
                        .iter()
                        .cloned()
                        .map(|item| convert::completion_item(item, buffer, encoding))
                        .collect(),
                    None => Vec::new(),
                };
                self.lists.insert(pending.document, LastList { id, items });
                Answer::Completion(CompletionList {
                    id,
                    revision: pending.revision,
                    incomplete,
                    items: converted,
                })
            }
            Kind::Resolve => Answer::Resolved(
                parse::<lsp_types::CompletionItem>(result)
                    .map(|item| Resolved {
                        detail: item.detail,
                        documentation: item.documentation.map(convert::documentation_markdown),
                    })
                    .unwrap_or_default(),
            ),
        };
        let _ = pending.reply.send(answer);
    }

    fn document_event(&mut self, event: &DocumentEvent) -> Result<(), String> {
        match event {
            DocumentEvent::Opened {
                id,
                path,
                language,
                text,
                revision,
            } => {
                let path = path
                    .as_ref()
                    .filter(|path| path.starts_with(&self.spec.root))
                    .filter(|_| language.as_ref() == Some(&self.spec.language));
                let uri = path.and_then(|path| uri_for(path));
                let (Some(path), Some(uri)) = (path, uri) else {
                    self.host(HostRequest::Untrack { document: *id });
                    return Ok(());
                };
                self.docs.insert(
                    *id,
                    Doc {
                        uri: uri.clone(),
                        path: path.clone(),
                        versions: VecDeque::from([(*revision, text.clone())]),
                    },
                );
                let language_id = self.spec.language_id.clone();
                self.notify::<DidOpenTextDocument>(DidOpenTextDocumentParams {
                    text_document: TextDocumentItem {
                        uri,
                        language_id,
                        version: version(*revision),
                        text: text.to_string(),
                    },
                })
            }
            DocumentEvent::Changed {
                id,
                revision,
                inverse,
                text,
            } => {
                let Some(doc) = self.docs.get_mut(id) else {
                    return Ok(());
                };
                doc.push(*revision, text.clone());
                let change = if self.sync == TextDocumentSyncKind::INCREMENTAL {
                    position::change(text, inverse, self.encoding)
                } else if self.sync == TextDocumentSyncKind::FULL {
                    lsp_types::TextDocumentContentChangeEvent {
                        range: None,
                        range_length: None,
                        text: text.to_string(),
                    }
                } else {
                    return Ok(());
                };
                let uri = doc.uri.clone();
                self.notify::<DidChangeTextDocument>(DidChangeTextDocumentParams {
                    text_document: VersionedTextDocumentIdentifier {
                        uri,
                        version: version(*revision),
                    },
                    content_changes: vec![change],
                })
            }
            DocumentEvent::Saved { id, .. } => {
                let (Some(doc), Some(include_text)) = (self.docs.get(id), self.save) else {
                    return Ok(());
                };
                let uri = doc.uri.clone();
                let text = include_text
                    .then(|| doc.latest().map(|(_, buffer)| buffer.to_string()))
                    .flatten();
                self.notify::<DidSaveTextDocument>(DidSaveTextDocumentParams {
                    text_document: TextDocumentIdentifier { uri },
                    text,
                })
            }
            DocumentEvent::Closed { id } => {
                self.pending.retain(|_, pending| pending.document != *id);
                self.lists.remove(id);
                let Some(doc) = self.docs.remove(id) else {
                    return Ok(());
                };
                self.notify::<DidCloseTextDocument>(DidCloseTextDocumentParams {
                    text_document: TextDocumentIdentifier { uri: doc.uri },
                })
            }
        }
    }

    fn server_message(&mut self, message: Value) -> Result<(), String> {
        let id = message.get("id").cloned();
        let method = message
            .get("method")
            .and_then(Value::as_str)
            .map(str::to_owned);
        match (id, method) {
            (Some(id), Some(method)) => self.server_request(id, &method, message),
            (None, Some(method)) => {
                self.server_notification(&method, message);
                Ok(())
            }
            (Some(id), None) => self.response(id, message),
            (None, None) => Ok(()),
        }
    }

    fn response(&mut self, id: Value, message: Value) -> Result<(), String> {
        let id = id.as_i64();
        match self.phase {
            Phase::Initializing { request } if id == Some(request) => {}
            Phase::ShuttingDown { request } if id == Some(request) => {
                self.phase = Phase::Exiting;
                return self.notify::<ExitNotification>(());
            }
            _ => {
                if let Some(pending) = id.and_then(|id| self.pending.remove(&id)) {
                    self.answer(pending, &message);
                }
                return Ok(());
            }
        }
        if let Some(error) = message.get("error") {
            let reason = error
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("initialize failed");
            return Err(reason.to_string());
        }
        let result: InitializeResult = parse(message.get("result"))
            .ok_or("the server's initialize reply could not be read")?;
        self.initialized(result)
    }

    fn server_request(&mut self, id: Value, method: &str, message: Value) -> Result<(), String> {
        match method {
            WorkDoneProgressCreate::METHOD
            | RegisterCapability::METHOD
            | UnregisterCapability::METHOD => self.respond(id, Value::Null),
            WorkspaceConfiguration::METHOD => {
                let items = parse::<ConfigurationParams>(message.get("params"))
                    .map_or(0, |params| params.items.len());
                self.respond(id, Value::Array(vec![Value::Null; items]))
            }
            _ => self.send(json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": {"code": METHOD_NOT_FOUND, "message": format!("{method} is not supported")},
            })),
        }
    }

    fn server_notification(&mut self, method: &str, message: Value) {
        match method {
            PublishDiagnostics::METHOD => {
                if let Some(params) = parse(message.get("params")) {
                    self.publish(params);
                }
            }
            ProgressNotification::METHOD => {
                if let Some(params) = parse(message.get("params")) {
                    self.progress(params);
                }
            }
            _ => {}
        }
    }

    fn publish(&mut self, params: PublishDiagnosticsParams) {
        let Some(path) = path_for(&params.uri) else {
            return;
        };
        let encoding = self.encoding;
        let open = self
            .docs
            .iter()
            .find(|(_, doc)| doc.uri == params.uri || doc.path == path)
            .map(|(id, _)| *id);
        let keep = open.and_then(|open| {
            self.pending
                .values()
                .filter(|pending| pending.document == open && pending.kind != Kind::Resolve)
                .map(|pending| pending.revision)
                .min()
        });
        let open = open.and_then(|open| self.docs.get_mut(&open));
        let (path, revision, items) = match open {
            Some(doc) => {
                let wanted = params.version.and_then(|v| u64::try_from(v).ok());
                let found = match wanted {
                    Some(version) => doc.at(version).map(|buffer| (version, buffer)),
                    None => doc.latest().map(|(version, buffer)| (*version, buffer)),
                };
                let Some((revision, buffer)) = found else {
                    return;
                };
                let items = convert(buffer, &params.diagnostics, encoding);
                let path = doc.path.clone();
                doc.forget_before(keep.map_or(revision, |keep| keep.min(revision)));
                (path, Some(revision), items)
            }
            None => {
                let Ok(text) = std::fs::read_to_string(&path) else {
                    return;
                };
                let items = convert(&Buffer::new(&text), &params.diagnostics, encoding);
                (path, None, items)
            }
        };
        self.host(HostRequest::PublishDiagnostics {
            path,
            revision,
            items,
        });
    }

    fn progress(&mut self, params: ProgressParams) {
        let token = match params.token {
            NumberOrString::Number(n) => n.to_string(),
            NumberOrString::String(s) => s,
        };
        let ProgressParamsValue::WorkDone(progress) = params.value;
        let fraction = |percentage: Option<u32>| match percentage {
            Some(p) => Progress::Fraction(p.min(100) as f32 / 100.),
            None => Progress::Intermediate,
        };
        match progress {
            WorkDoneProgress::Begin(begin) => {
                let key = self.next_job;
                self.next_job += 1;
                let title: SharedString = format!("{}: {}", self.spec.command, begin.title).into();
                self.progress.insert(token, (key, title.clone()));
                self.job(key, title, JobState::Running(fraction(begin.percentage)));
            }
            WorkDoneProgress::Report(report) => {
                if let Some((key, title)) = self.progress.get(&token).cloned() {
                    self.job(key, title, JobState::Running(fraction(report.percentage)));
                }
            }
            WorkDoneProgress::End(_) => {
                if let Some((key, title)) = self.progress.remove(&token) {
                    self.job(key, title, JobState::Done);
                }
            }
        }
    }
}

fn capabilities() -> ClientCapabilities {
    ClientCapabilities {
        general: Some(GeneralClientCapabilities {
            position_encodings: Some(vec![
                PositionEncodingKind::UTF8,
                PositionEncodingKind::UTF16,
            ]),
            ..Default::default()
        }),
        text_document: Some(TextDocumentClientCapabilities {
            synchronization: Some(TextDocumentSyncClientCapabilities {
                did_save: Some(true),
                ..Default::default()
            }),
            publish_diagnostics: Some(PublishDiagnosticsClientCapabilities {
                version_support: Some(true),
                ..Default::default()
            }),
            hover: Some(lsp_types::HoverClientCapabilities {
                content_format: Some(vec![MarkupKind::Markdown, MarkupKind::PlainText]),
                ..Default::default()
            }),
            completion: Some(lsp_types::CompletionClientCapabilities {
                context_support: Some(true),
                completion_item: Some(lsp_types::CompletionItemCapability {
                    snippet_support: Some(false),
                    insert_replace_support: Some(false),
                    documentation_format: Some(vec![MarkupKind::Markdown, MarkupKind::PlainText]),
                    label_details_support: Some(true),
                    resolve_support: Some(lsp_types::CompletionItemCapabilityResolveSupport {
                        properties: vec!["documentation".into(), "detail".into()],
                    }),
                    ..Default::default()
                }),
                ..Default::default()
            }),
            ..Default::default()
        }),
        window: Some(WindowClientCapabilities {
            work_done_progress: Some(true),
            ..Default::default()
        }),
        workspace: Some(WorkspaceClientCapabilities {
            workspace_folders: Some(true),
            configuration: Some(true),
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn convert(
    buffer: &Buffer,
    items: &[lsp_types::Diagnostic],
    encoding: Encoding,
) -> Vec<Diagnostic> {
    items
        .iter()
        .map(|item| Diagnostic {
            range: position::range(buffer, item.range, encoding),
            severity: match item.severity {
                Some(DiagnosticSeverity::WARNING) => Severity::Warning,
                Some(DiagnosticSeverity::INFORMATION) => Severity::Info,
                Some(DiagnosticSeverity::HINT) => Severity::Hint,
                _ => Severity::Error,
            },
            message: item.message.clone(),
            source: item.source.clone(),
        })
        .collect()
}

fn version(revision: u64) -> i32 {
    i32::try_from(revision).unwrap_or(i32::MAX)
}

fn parse<T: DeserializeOwned>(value: Option<&Value>) -> Option<T> {
    serde_json::from_value(value?.clone()).ok()
}

fn uri_for(path: &Path) -> Option<Uri> {
    url::Url::from_file_path(path).ok()?.as_str().parse().ok()
}

fn path_for(uri: &Uri) -> Option<PathBuf> {
    let path = url::Url::parse(uri.as_str()).ok()?.to_file_path().ok()?;
    Some(upper_drive(path))
}

fn upper_drive(path: PathBuf) -> PathBuf {
    use std::path::{Component, Prefix};
    let mut components = path.components();
    let Some(Component::Prefix(prefix)) = components.next() else {
        return path;
    };
    let drive = match prefix.kind() {
        Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) if letter.is_ascii_lowercase() => {
            letter.to_ascii_uppercase()
        }
        _ => return path,
    };
    let verbatim = matches!(prefix.kind(), Prefix::VerbatimDisk(_));
    let mut fixed = PathBuf::from(if verbatim {
        format!(r"\\?\{}:", drive as char)
    } else {
        format!("{}:", drive as char)
    });
    fixed.push(components.as_path());
    fixed
}

#[cfg(test)]
mod tests {
    use super::*;
    use lsp_types::{Position, Range};

    fn lsp_diagnostic(range: Range, severity: Option<DiagnosticSeverity>) -> lsp_types::Diagnostic {
        lsp_types::Diagnostic {
            range,
            severity,
            message: "m".into(),
            source: Some("rustc".into()),
            ..Default::default()
        }
    }

    #[test]
    fn converts_ranges_and_severities() {
        let buffer = Buffer::new("let é = 1;\nfoo");
        let items = [
            lsp_diagnostic(
                Range::new(Position::new(0, 4), Position::new(0, 5)),
                Some(DiagnosticSeverity::WARNING),
            ),
            lsp_diagnostic(Range::new(Position::new(1, 0), Position::new(1, 3)), None),
        ];
        let converted = convert(&buffer, &items, Encoding::Utf16);
        assert_eq!(converted[0].range, 4..6);
        assert_eq!(converted[0].severity, Severity::Warning);
        assert_eq!(converted[1].range, 12..15);
        assert_eq!(converted[1].severity, Severity::Error);
        assert_eq!(converted[1].source.as_deref(), Some("rustc"));
    }

    #[test]
    fn paths_round_trip_through_uris() {
        let path = std::env::temp_dir().join("wöof dir").join("main.rs");
        let uri = uri_for(&path).unwrap();
        assert!(uri.as_str().starts_with("file:///") || uri.as_str().starts_with("file://"));
        assert_eq!(path_for(&uri), Some(path));
    }

    #[cfg(windows)]
    #[test]
    fn server_uris_with_lowercase_drives_match_editor_paths() {
        let uri: Uri = "file:///c%3A/Users/a%20b/main.rs".parse().unwrap();
        assert_eq!(path_for(&uri), Some(PathBuf::from(r"C:\Users\a b\main.rs")));
        assert_eq!(
            upper_drive(PathBuf::from(r"\\?\d:\x")),
            PathBuf::from(r"\\?\D:\x")
        );
        assert_eq!(upper_drive(PathBuf::from(r"E:\x")), PathBuf::from(r"E:\x"));
    }

    #[test]
    fn documents_keep_versions_until_the_server_catches_up() {
        let mut doc = Doc {
            uri: "file:///a.rs".parse().unwrap(),
            path: PathBuf::from("a.rs"),
            versions: VecDeque::from([(1, Buffer::new("a")), (2, Buffer::new("ab"))]),
        };
        doc.versions.push_back((3, Buffer::new("abc")));
        assert_eq!(doc.at(2).map(Buffer::to_string).as_deref(), Some("ab"));
        doc.forget_before(3);
        assert!(doc.at(2).is_none());
        assert_eq!(doc.latest().map(|(v, _)| *v), Some(3));
        doc.forget_before(9);
        assert_eq!(doc.versions.len(), 1);
    }
}

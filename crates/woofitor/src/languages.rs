use futures::StreamExt;
use futures::channel::mpsc;
use futures::future::{FutureExt, Shared};
use gpui::{AsyncApp, Context, Entity, Global, SharedString, Task};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tree_sitter::{
    Language, LanguageError, Parser, Query, QueryError, WasmError, WasmStore, wasmtime,
};

use crate::jobs::{GlobalJobs, JobId, JobState, Jobs, Progress};
use crate::settings::config_dir;

const BUILTIN_LANGUAGES: &str = include_str!("../assets/languages.toml");
const MAX_GRAMMAR_BYTES: u64 = 64 * 1024 * 1024;
const READ_CHUNK: usize = 64 * 1024;

#[derive(Deserialize, Clone)]
struct Source {
    url: String,
    sha256: String,
}

#[derive(Deserialize, Clone)]
struct LanguageConfig {
    extensions: Vec<String>,
    wasm: Source,
    highlights: Vec<Source>,
    #[serde(default)]
    language_server: Option<ServerConfig>,
}

#[derive(Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ServerConfig {
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub roots: Vec<String>,
    #[serde(default)]
    pub language_id: Option<String>,
}

struct Files {
    wasm: Vec<u8>,
    highlights: Vec<Vec<u8>>,
}

type Manifest = BTreeMap<String, LanguageConfig>;

pub struct Grammar {
    pub name: SharedString,
    pub language: Language,
    pub highlights: Query,
}

pub type Loading = Shared<Task<Result<Arc<Grammar>, SharedString>>>;

pub struct Languages {
    manifest: Manifest,
    cache_dir: Option<PathBuf>,
    engine: wasmtime::Engine,
    store: Arc<Mutex<WasmStore>>,
    loading: HashMap<SharedString, Loading>,
}

pub struct GlobalLanguages(pub Entity<Languages>);

impl Global for GlobalLanguages {}

impl Languages {
    pub fn new(_cx: &mut Context<Self>) -> Self {
        let dir = config_dir();
        let engine = wasmtime::Engine::default();
        let store = WasmStore::new(&engine).expect("default wasmtime engine creates a wasm store");
        Self {
            manifest: load_manifest(dir.as_deref()),
            cache_dir: dir.map(|d| d.join("grammars")),
            engine,
            store: Arc::new(Mutex::new(store)),
            loading: HashMap::new(),
        }
    }

    pub fn parser(&self, grammar: &Grammar) -> Result<Parser, LoadError> {
        let mut parser = Parser::new();
        parser.set_wasm_store(WasmStore::new(&self.engine)?)?;
        parser.set_language(&grammar.language)?;
        Ok(parser)
    }

    pub fn for_path(&self, path: &Path) -> Option<SharedString> {
        let extension = path.extension()?.to_str()?;
        self.manifest
            .iter()
            .find(|(_, config)| {
                config
                    .extensions
                    .iter()
                    .any(|e| e.eq_ignore_ascii_case(extension))
            })
            .map(|(name, _)| SharedString::from(name.clone()))
    }

    pub fn server_for(&self, language: &str) -> Option<ServerConfig> {
        self.manifest.get(language)?.language_server.clone()
    }

    pub fn grammar(&mut self, name: &str, cx: &mut Context<Self>) -> Option<Loading> {
        if let Some(loading) = self.loading.get(name) {
            return Some(loading.clone());
        }
        let config = self.manifest.get(name)?.clone();
        let name = SharedString::from(name.to_string());
        let loading = self.spawn_load(name.clone(), config, cx).shared();
        self.loading.insert(name, loading.clone());
        Some(loading)
    }

    fn spawn_load(
        &self,
        name: SharedString,
        config: LanguageConfig,
        cx: &mut Context<Self>,
    ) -> Task<Result<Arc<Grammar>, SharedString>> {
        let dir = self.cache_dir.as_ref().map(|d| d.join(name.as_ref()));
        let store = self.store.clone();
        let jobs = cx.global::<GlobalJobs>().0.clone();

        cx.spawn(async move |this, cx| {
            let mut job = None;
            let result = resolve(&name, config, dir, store, &jobs, &mut job, cx).await;

            match &result {
                Ok(_) => {
                    if let Some(id) = job {
                        jobs.update(cx, |jobs, cx| jobs.update(id, JobState::Done, cx));
                    }
                }
                Err(err) => {
                    let id = job.unwrap_or_else(|| {
                        jobs.update(cx, |jobs, cx| {
                            jobs.start(format!("Loading {name} grammar"), cx)
                        })
                    });
                    let reason = SharedString::from(err.to_string());
                    jobs.update(cx, |jobs, cx| jobs.update(id, JobState::Failed(reason), cx));
                    this.update(cx, |this, _| {
                        this.loading.remove(&name);
                    })
                    .ok();
                }
            }

            result
                .map(Arc::new)
                .map_err(|err| SharedString::from(err.to_string()))
        })
    }
}

async fn resolve(
    name: &SharedString,
    config: LanguageConfig,
    dir: Option<PathBuf>,
    store: Arc<Mutex<WasmStore>>,
    jobs: &Entity<Jobs>,
    job: &mut Option<JobId>,
    cx: &mut AsyncApp,
) -> Result<Grammar, LoadError> {
    let cached = {
        let config = config.clone();
        let dir = dir.clone();
        cx.background_executor()
            .spawn(async move { dir.and_then(|dir| read_cache(&dir, &config)) })
            .await
    };

    let files = match cached {
        Some(files) => files,
        None => {
            let id = jobs.update(cx, |jobs, cx| {
                jobs.start(format!("Fetching {name} grammar"), cx)
            });
            *job = Some(id);

            let (tx, mut rx) = mpsc::unbounded::<(u64, Option<u64>)>();
            let download = cx.background_executor().spawn(async move {
                let files = fetch(&config, |done, total| {
                    tx.unbounded_send((done, total)).ok();
                })?;
                if let Some(dir) = dir
                    && let Err(err) = write_cache(&dir, &config, &files)
                {
                    eprintln!("woofitor: can't cache grammar in {}: {err}", dir.display());
                }
                Ok::<_, LoadError>(files)
            });

            while let Some((done, total)) = rx.next().await {
                let progress = match total {
                    Some(total) if total > 0 => Progress::Fraction(done as f32 / total as f32),
                    _ => Progress::Intermediate,
                };
                jobs.update(cx, |jobs, cx| {
                    jobs.update(id, JobState::Running(progress), cx)
                });
            }
            download.await?
        }
    };

    let name = name.clone();
    cx.background_executor()
        .spawn(async move { load_grammar(name, &store, &files) })
        .await
}

fn load_grammar(
    name: SharedString,
    store: &Mutex<WasmStore>,
    files: &Files,
) -> Result<Grammar, LoadError> {
    let language = store
        .lock()
        .map_err(|_| LoadError::StorePoisoned)?
        .load_language(&name, &files.wasm)?;
    let mut source = String::new();
    for file in &files.highlights {
        source.push_str(std::str::from_utf8(file).map_err(|_| LoadError::NotUtf8)?);
        source.push('\n');
    }
    let highlights = Query::new(&language, &source)?;
    Ok(Grammar {
        name,
        language,
        highlights,
    })
}

fn fetch(config: &LanguageConfig, progress: impl Fn(u64, Option<u64>)) -> Result<Files, LoadError> {
    let wasm = ureq::get(&config.wasm.url).call()?.into_body();
    let highlights = config
        .highlights
        .iter()
        .map(|source| Ok(ureq::get(&source.url).call()?.into_body()))
        .collect::<Result<Vec<_>, LoadError>>()?;
    let total = std::iter::once(&wasm)
        .chain(&highlights)
        .map(ureq::Body::content_length)
        .sum::<Option<u64>>();

    let mut done = 0;
    let wasm = read_body(wasm, &config.wasm, total, &mut done, &progress)?;
    let highlights = highlights
        .into_iter()
        .zip(&config.highlights)
        .map(|(body, source)| read_body(body, source, total, &mut done, &progress))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Files { wasm, highlights })
}

fn read_body(
    body: ureq::Body,
    source: &Source,
    total: Option<u64>,
    done: &mut u64,
    progress: &impl Fn(u64, Option<u64>),
) -> Result<Vec<u8>, LoadError> {
    let mut reader = body.into_with_config().limit(MAX_GRAMMAR_BYTES).reader();
    let mut bytes = Vec::new();
    let mut chunk = vec![0; READ_CHUNK];
    loop {
        let n = match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => n,
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(err) => return Err(err.into()),
        };
        bytes.extend_from_slice(&chunk[..n]);
        *done += n as u64;
        progress(*done, total);
    }
    verify(&bytes, source)?;
    Ok(bytes)
}

fn verify(bytes: &[u8], source: &Source) -> Result<(), LoadError> {
    let actual = sha256_hex(bytes);
    if actual.eq_ignore_ascii_case(&source.sha256) {
        Ok(())
    } else {
        Err(LoadError::Checksum {
            url: source.url.clone(),
            expected: source.sha256.clone(),
            actual,
        })
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn cache_path(dir: &Path, source: &Source, extension: &str) -> PathBuf {
    dir.join(format!(
        "{}.{extension}",
        source.sha256.to_ascii_lowercase()
    ))
}

fn read_cache(dir: &Path, config: &LanguageConfig) -> Option<Files> {
    let read = |source: &Source, extension: &str| {
        let bytes = std::fs::read(cache_path(dir, source, extension)).ok()?;
        verify(&bytes, source).is_ok().then_some(bytes)
    };
    Some(Files {
        wasm: read(&config.wasm, "wasm")?,
        highlights: config
            .highlights
            .iter()
            .map(|source| read(source, "scm"))
            .collect::<Option<_>>()?,
    })
}

fn write_cache(dir: &Path, config: &LanguageConfig, files: &Files) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    write_atomic(&cache_path(dir, &config.wasm, "wasm"), &files.wasm)?;
    for (source, bytes) in config.highlights.iter().zip(&files.highlights) {
        write_atomic(&cache_path(dir, source, "scm"), bytes)?;
    }
    Ok(())
}

fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    static NEXT_TMP: AtomicU64 = AtomicU64::new(0);

    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(
        ".woofitor-tmp-{}-{}",
        std::process::id(),
        NEXT_TMP.fetch_add(1, Ordering::Relaxed)
    ));
    let tmp = PathBuf::from(tmp);

    let written = std::fs::File::create(&tmp)
        .and_then(|mut file| file.write_all(bytes).and_then(|()| file.sync_all()))
        .and_then(|()| std::fs::rename(&tmp, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

fn load_manifest(dir: Option<&Path>) -> Manifest {
    let mut manifest: Manifest =
        toml::from_str(BUILTIN_LANGUAGES).expect("built-in languages are valid");
    if let Some(path) = dir.map(|d| d.join("languages.toml")).filter(|p| p.exists()) {
        match std::fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|s| toml::from_str::<Manifest>(&s).map_err(|e| e.to_string()))
        {
            Ok(user) => manifest.extend(user),
            Err(err) => eprintln!("woofitor: ignoring {}: {err}", path.display()),
        }
    }
    manifest
}

#[derive(Debug)]
pub enum LoadError {
    Http(ureq::Error),
    Io(io::Error),
    Checksum {
        url: String,
        expected: String,
        actual: String,
    },
    NotUtf8,
    StorePoisoned,
    Wasm(WasmError),
    Query(QueryError),
    Language(LanguageError),
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Http(err) => write!(f, "{err}"),
            Self::Io(err) => write!(f, "{err}"),
            Self::Checksum {
                url,
                expected,
                actual,
            } => write!(
                f,
                "checksum mismatch for {url}: expected {expected}, got {actual}"
            ),
            Self::NotUtf8 => write!(f, "highlight query is not valid UTF-8"),
            Self::StorePoisoned => write!(f, "wasm store is unusable after an earlier panic"),
            Self::Wasm(err) => write!(f, "{err}"),
            Self::Query(err) => write!(f, "{err}"),
            Self::Language(err) => write!(f, "{err}"),
        }
    }
}

impl From<ureq::Error> for LoadError {
    fn from(err: ureq::Error) -> Self {
        Self::Http(err)
    }
}

impl From<io::Error> for LoadError {
    fn from(err: io::Error) -> Self {
        Self::Io(err)
    }
}

impl From<WasmError> for LoadError {
    fn from(err: WasmError) -> Self {
        Self::Wasm(err)
    }
}

impl From<LanguageError> for LoadError {
    fn from(err: LanguageError) -> Self {
        Self::Language(err)
    }
}

impl From<QueryError> for LoadError {
    fn from(err: QueryError) -> Self {
        Self::Query(err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_manifest_parses() {
        let manifest = load_manifest(None);
        assert!(manifest.contains_key("rust"));
    }

    #[test]
    fn checksum_is_lowercase_hex() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn verify_rejects_wrong_hash() {
        let source = Source {
            url: "test".into(),
            sha256: sha256_hex(b"a"),
        };
        assert!(verify(b"a", &source).is_ok());
        assert!(matches!(
            verify(b"b", &source),
            Err(LoadError::Checksum { .. })
        ));
    }
}

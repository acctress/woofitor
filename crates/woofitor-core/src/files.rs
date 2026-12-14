use ignore::WalkBuilder;
use std::fmt;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};

const BATCH: usize = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    File,
    Dir,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub rel: PathBuf,
    pub kind: EntryKind,
}

#[derive(Debug)]
pub enum ScanError {
    NotADir(PathBuf),
    Io(std::io::Error),
}

impl fmt::Display for ScanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotADir(path) => write!(f, "{} is not a directory", path.display()),
            Self::Io(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for ScanError {}

impl From<std::io::Error> for ScanError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err)
    }
}

pub fn scan(
    root: &Path,
    mut emit: impl FnMut(Vec<Entry>) -> ControlFlow<()>,
) -> Result<(), ScanError> {
    if !std::fs::metadata(root)?.is_dir() {
        return Err(ScanError::NotADir(root.to_path_buf()));
    }

    let walk = WalkBuilder::new(root)
        .hidden(false)
        .require_git(false)
        .filter_entry(|e| e.file_name() != ".git")
        .sort_by_file_name(|a, b| a.cmp(b))
        .build();

    let mut batch = Vec::with_capacity(BATCH);
    for entry in walk.flatten() {
        if entry.depth() == 0 {
            continue;
        }
        let Some(file_type) = entry.file_type() else {
            continue;
        };
        let kind = if file_type.is_dir() {
            EntryKind::Dir
        } else if file_type.is_file() {
            EntryKind::File
        } else {
            continue;
        };
        let Ok(rel) = entry.path().strip_prefix(root) else {
            continue;
        };

        batch.push(Entry {
            rel: rel.to_path_buf(),
            kind,
        });
        if batch.len() == BATCH
            && emit(std::mem::replace(&mut batch, Vec::with_capacity(BATCH))).is_break()
        {
            return Ok(());
        }
    }

    if !batch.is_empty() {
        let _ = emit(batch);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn write(root: &Path, rel: &str, contents: &str) {
        let path = root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }

    fn collect(root: &Path) -> Vec<Entry> {
        let mut all = Vec::new();
        scan(root, |batch| {
            all.extend(batch);
            ControlFlow::Continue(())
        })
        .unwrap();
        all
    }

    fn files(entries: &[Entry]) -> Vec<String> {
        entries
            .iter()
            .filter(|e| e.kind == EntryKind::File)
            .map(|e| e.rel.to_string_lossy().replace('\\', "/"))
            .collect()
    }

    #[test]
    fn respects_gitignore_including_nested() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(root, ".gitignore", "target/\n*.log\n");
        write(root, "src/main.rs", "");
        write(root, "target/debug/out", "");
        write(root, "run.log", "");
        write(root, "sub/.gitignore", "secret.txt\n");
        write(root, "sub/secret.txt", "");
        write(root, "sub/kept.txt", "");

        assert_eq!(
            files(&collect(root)),
            [
                ".gitignore",
                "src/main.rs",
                "sub/.gitignore",
                "sub/kept.txt"
            ]
        );
    }

    #[test]
    fn skips_dot_git_but_keeps_other_dotfiles() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(root, ".git/HEAD", "");
        write(root, ".github/ci.yml", "");
        write(root, ".gitignore", "");

        assert_eq!(files(&collect(root)), [".github/ci.yml", ".gitignore"]);
    }

    #[test]
    fn paths_are_relative_sorted_and_dirs_are_reported() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(root, "b.txt", "");
        write(root, "a/z.txt", "");
        write(root, "a/y.txt", "");

        let entries = collect(root);
        assert_eq!(files(&entries), ["a/y.txt", "a/z.txt", "b.txt"]);
        assert!(entries.contains(&Entry {
            rel: PathBuf::from("a"),
            kind: EntryKind::Dir,
        }));
        assert!(entries.iter().all(|e| e.rel.is_relative()));
    }

    #[test]
    fn break_stops_the_walk() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for i in 0..BATCH * 3 {
            write(root, &format!("f{i:05}.txt"), "");
        }

        let mut batches = 0;
        scan(root, |_| {
            batches += 1;
            ControlFlow::Break(())
        })
        .unwrap();
        assert_eq!(batches, 1);
    }

    #[test]
    fn file_root_is_not_a_dir() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("x.txt");
        fs::write(&file, "").unwrap();

        assert!(matches!(
            scan(&file, |_| ControlFlow::Continue(())),
            Err(ScanError::NotADir(_))
        ));
    }
}

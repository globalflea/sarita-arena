// Copyright (c) 2026 the Sarita project authors

//! A description's files: the one being loaded and everything it imports, each parsed once.

use std::collections::HashSet;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

use crate::error::{Issues, Place};
use crate::limits;
use crate::{parser, syntax};

/// Reads a file: its text, or why it cannot be read.
pub type Reader<'a> = dyn FnMut(&Path) -> Result<String, String> + 'a;

/// The names and texts of the files read, by file index.
#[derive(Debug, Default)]
pub(crate) struct Sources {
    names: Vec<String>,
    texts: Vec<String>,
}

impl Sources {
    pub(crate) fn name(&self, file: usize) -> &str {
        self.names.get(file).map_or("", String::as_str)
    }

    pub(crate) fn text(&self, file: usize) -> &str {
        self.texts.get(file).map_or("", String::as_str)
    }

    pub(crate) fn names(&self) -> &[String] {
        &self.names
    }
}

/// The reader for files on disk: at most [`limits::FILE_BYTES`], as UTF-8.
pub(crate) fn read_from_disk(path: &Path) -> Result<String, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    let most = u64::try_from(limits::FILE_BYTES).unwrap_or(u64::MAX);
    file.take(most.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    String::from_utf8(bytes).map_err(|_| "it is not UTF-8 text".to_owned())
}

/// Parses `root` (its text already read) and the files it imports. The first file is `root`.
pub(crate) fn read_all(
    root: &Path,
    text: String,
    reader: &mut Reader<'_>,
    issues: &mut Issues,
) -> (Sources, Vec<syntax::File>) {
    let mut loading = Loading {
        sources: Sources::default(),
        files: Vec::new(),
        seen: HashSet::new(),
        open: Vec::new(),
        reader,
        issues,
    };
    loading.file(normal(root), text);
    (loading.sources, loading.files)
}

struct Loading<'a, 'r> {
    sources: Sources,
    files: Vec<syntax::File>,
    seen: HashSet<PathBuf>,
    /// The files whose imports are being read, outermost first.
    open: Vec<PathBuf>,
    reader: &'a mut Reader<'r>,
    issues: &'a mut Issues,
}

impl Loading<'_, '_> {
    fn file(&mut self, path: PathBuf, text: String) {
        let index = self.files.len();
        self.sources.names.push(path.display().to_string());
        self.seen.insert(path.clone());
        let parsed = if text.len() > limits::FILE_BYTES {
            let start = Place {
                file: index,
                line: 1,
                column: 1,
            };
            self.issues.add(
                start,
                format!("the file is larger than {} bytes", limits::FILE_BYTES),
            );
            syntax::File::default()
        } else {
            parser::parse_file(&text, index, self.issues)
        };
        self.sources.texts.push(text);
        let imports = parsed.imports.clone();
        self.files.push(parsed);
        self.open.push(path);
        for import in &imports {
            self.import(import);
        }
        self.open.pop();
    }

    fn import(&mut self, import: &syntax::Import) {
        let written = Path::new(&import.path);
        if !written.is_relative() || written.extension().is_none_or(|e| e != "awire") {
            self.issues.add_expecting(
                import.place,
                format!("cannot import \"{}\"", import.path),
                "a relative path to a file ending in `.awire`",
            );
            return;
        }
        let folder = self
            .open
            .last()
            .and_then(|p| p.parent())
            .unwrap_or(Path::new(""));
        let path = normal(&folder.join(written));
        if let Some(from) = self.open.iter().position(|p| *p == path) {
            let mut chain: Vec<String> = self
                .open
                .iter()
                .skip(from)
                .map(|p| p.display().to_string())
                .collect();
            chain.push(path.display().to_string());
            self.issues.add(
                import.place,
                format!("circular import: {}", chain.join(" → ")),
            );
        } else if self.seen.contains(&path) {
            // Imported by another way already: its types are there.
        } else if self.open.len() > limits::IMPORT_DEPTH || self.files.len() >= limits::FILES {
            self.issues.add(
                import.place,
                format!(
                    "too many imports (at most {} deep and {} files)",
                    limits::IMPORT_DEPTH,
                    limits::FILES
                ),
            );
        } else {
            match (self.reader)(&path) {
                Ok(text) => self.file(path, text),
                Err(reason) => self.issues.add(
                    import.place,
                    format!("cannot read '{}': {reason}", path.display()),
                ),
            }
        }
    }
}

/// `path` without `.` and with `name/..` taken out, by its text alone.
fn normal(path: &Path) -> PathBuf {
    let mut parts: Vec<Component<'_>> = Vec::new();
    for part in path.components() {
        match (part, parts.last()) {
            (Component::CurDir, _) => {}
            (Component::ParentDir, Some(Component::Normal(_))) => {
                parts.pop();
            }
            _ => parts.push(part),
        }
    }
    parts.iter().collect()
}

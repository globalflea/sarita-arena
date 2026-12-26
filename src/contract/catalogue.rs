// Copyright (c) 2026 the Sarita project authors

//! The message catalogue: the messages that can be sent, each with the fields a form needs, in one format from two
//! sources: the operations of an OpenAPI 3.0 or 3.1 document ([`Catalogue::open_api`]) and the messages of a
//! described protocol ([`Catalogue::described`]). There is one
//! JSON form ([`Catalogue::to_json`]); serve mode and the command line both answer with it.
//!
//! What a form cannot show field by field is never dropped: the field is there, `raw`, with the reason.
//!
//! Documents and descriptions are untrusted. Every bound is a constant here; past one of them a field is `raw`, or the
//! catalogue is `truncated`, or the document is refused.

mod budget;
mod described;
mod error;
mod field;
mod openapi;

use std::cell::Cell;
use std::path::Path;

use sarita_arena_wire::Protocol;
use serde_json::{Map, Value as Json, json};

pub use error::{CatalogueError, Problem};
pub use field::{Alternative, Choice, Field, Place};

/// The most bytes read of a specification: the file and every file it refers to, together.
pub const MAX_CATALOGUE_BYTES: usize = 16 << 20;
/// The most files a specification may refer to.
pub const MAX_CATALOGUE_FILES: usize = 64;
/// The most entries of one catalogue; the rest is cut (`truncated`), and a filter narrows it.
pub const MAX_ENTRIES: usize = 500;
/// Levels of fields within fields; what is deeper is `raw`.
pub const MAX_FIELD_DEPTH: usize = 16;
/// About the most bytes of one entry; the fields that go past it are `raw`.
pub const MAX_ENTRY_BYTES: usize = 512 << 10;
/// About the most bytes of a catalogue; entries that go past it are cut (`truncated`).
pub const MAX_ANSWER_BYTES: usize = 8 << 20;
/// The most characters of a description or summary; a longer one is cut and ends in `…`.
pub const MAX_DESCRIPTION: usize = 2000;
/// The most bytes of a default, an example or a list of values; a larger default or example is left out and named in
/// `omitted`, a field with a larger list of values is `raw`.
pub const MAX_VALUE_BYTES: usize = 16 << 10;
/// The most problems listed.
pub const MAX_PROBLEMS: usize = 100;

/// Reads a file that a specification refers to, by the path in the reference (relative to the folder of the
/// specification): its text, or why it is not read.
pub type FileReader<'a> = dyn FnMut(&str) -> Result<String, String> + 'a;

/// The messages of one source.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Catalogue {
    /// `openapi` or `protocol`.
    pub kind: &'static str,
    /// The file, or the protocol's name.
    pub name: String,
    /// `info.title`, or the protocol's name.
    pub title: String,
    /// `info.version`.
    pub version: Option<String>,
    /// The tags with entries, in the order of the groups: name and description.
    pub tags: Vec<(String, Option<String>)>,
    /// The entries: by tag in file order (untagged last), or in the description's order.
    pub entries: Vec<Entry>,
    /// How many entries there are, those cut included (with a filter: how many match).
    pub total: usize,
    /// Mistakes in the source that did not stop it from being read.
    pub problems: Vec<Problem>,
}

/// One message that can be sent.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Entry {
    /// Unique in the catalogue and stable for a given source.
    pub id: String,
    /// `operation` or `message`.
    pub kind: &'static str,
    /// The operation's tags.
    pub tags: Vec<String>,
    /// What else there is to say, by its name in the JSON form.
    pub details: Map<String, Json>,
    /// Parameters, then the body (the field without a name whose place is `body`).
    pub fields: Vec<Field>,
    /// The answers it may get.
    pub answers: Vec<Answer>,
}

/// An answer to a message.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Answer {
    /// Its status, description and content type; or its message and the entry of it.
    pub details: Map<String, Json>,
    /// Its JSON body.
    pub body: Option<Field>,
}

impl Catalogue {
    /// The catalogue of an OpenAPI file on disk; the files it refers to are read from disk too. `filter`: see
    /// [`Catalogue::open_api`].
    ///
    /// # Errors
    /// As [`Catalogue::open_api`]; the file cannot be read.
    pub fn load(path: &Path, filter: Option<&str>) -> Result<Catalogue, CatalogueError> {
        let name = path.display().to_string();
        let left = Cell::new(MAX_CATALOGUE_BYTES);
        let text = read_file(path, &left).map_err(|why| CatalogueError::Unreadable {
            file: name.clone(),
            why,
            place: None,
        })?;
        let folder = path.parent().unwrap_or(Path::new(""));
        Catalogue::open_api(&name, &text, filter, &mut |file| {
            read_file(&folder.join(file), &left)
        })
    }

    /// The catalogue of an OpenAPI 3.0 or 3.1 document called `name`. Only the entries whose identifier, path,
    /// summary or tags hold `filter` (whatever the case of letters). References resolve against this document, as a
    /// contract's do; one to another file goes through `files`, one to a URL is never followed.
    ///
    /// # Errors
    /// The text does not parse, is too large, or is no OpenAPI 3.0 or 3.1 document.
    pub fn open_api(
        name: &str,
        text: &str,
        filter: Option<&str>,
        files: &mut FileReader<'_>,
    ) -> Result<Catalogue, CatalogueError> {
        openapi::read(name, text, filter, files)
    }

    /// The catalogue of a described protocol: the messages of each direction, then the type that holds them. `filter`
    /// as for [`Catalogue::open_api`].
    pub fn described(protocol: &Protocol, filter: Option<&str>) -> Catalogue {
        described::read(protocol, filter)
    }

    /// Whether entries were cut.
    pub fn truncated(&self) -> bool {
        self.entries.len() < self.total
    }

    /// The JSON form.
    pub fn to_json(&self) -> Json {
        let tags = self.tags.iter().map(|(name, description)| {
            let mut out = Map::from_iter([("name".to_owned(), json!(name))]);
            if let Some(text) = description {
                out.insert("description".to_owned(), json!(text));
            }
            Json::Object(out)
        });
        json!({
            "source": { "kind": self.kind, "name": self.name },
            "title": self.title,
            "version": self.version,
            "tags": tags.collect::<Vec<_>>(),
            "entries": self.entries.iter().map(Entry::to_json).collect::<Vec<_>>(),
            "total": self.total,
            "truncated": self.truncated(),
            "problems": self.problems.iter().map(Problem::to_json).collect::<Vec<_>>(),
        })
    }
}

impl Entry {
    /// The JSON form.
    pub fn to_json(&self) -> Json {
        let mut out = self.details.clone();
        let mut put = |key: &str, value| out.insert(key.to_owned(), value);
        put("id", json!(self.id));
        put("kind", json!(self.kind));
        put("tags", json!(self.tags));
        put("fields", self.fields.iter().map(Field::to_json).collect());
        let answers = self.answers.iter().map(|answer| {
            let mut out = answer.details.clone();
            if let Some(body) = &answer.body {
                out.insert("body".to_owned(), body.to_json());
            }
            Json::Object(out)
        });
        put("answers", answers.collect());
        Json::Object(out)
    }
}

/// A file of at most the bytes `left`, which it takes from them.
fn read_file(path: &Path, left: &Cell<usize>) -> Result<String, String> {
    use std::io::Read;
    let most = u64::try_from(left.get()).unwrap_or(u64::MAX);
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|file| file.take(most.saturating_add(1)).read_to_end(&mut bytes))
        .map_err(|error| error.to_string())?;
    let rest = left.get().checked_sub(bytes.len());
    left.set(rest.ok_or_else(too_many_bytes)?);
    String::from_utf8(bytes).map_err(|_| "not UTF-8 text".to_owned())
}

/// Why a specification is too large.
fn too_many_bytes() -> String {
    format!("larger than {MAX_CATALOGUE_BYTES} bytes (a specification and the files it refers to)")
}

/// `text` of at most [`MAX_DESCRIPTION`] characters.
fn shortened(text: &str) -> String {
    match text.char_indices().nth(MAX_DESCRIPTION) {
        Some((end, _)) => format!("{}…", text.get(..end).unwrap_or_default()),
        None => text.to_owned(),
    }
}

/// Whether one of `texts` holds `filter` (no filter: yes), whatever the case of letters.
fn matches<'t>(filter: Option<&str>, texts: impl IntoIterator<Item = &'t str>) -> bool {
    let Some(filter) = filter.map(str::to_lowercase) else {
        return true;
    };
    texts
        .into_iter()
        .any(|text| text.to_lowercase().contains(&filter))
}

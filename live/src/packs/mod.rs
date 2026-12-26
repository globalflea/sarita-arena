// Copyright (c) 2026 the Sarita project authors

//! The registry of protocol packs: the one place
//! that knows every protocol a live run can name with `protocol:`. A [`Pack`] is one of three kinds: built into the
//! runner ([`BuiltIn`]), a description (a folder with a `protocol.awire`, found on a [`SearchPath`]), or a program (an
//! adapter that an environment declares).
//!
//! What a run asks of a pack goes through [`Capabilities`]: the settings it accepts, the readiness probe, the reset and
//! the unsolicited messages. [`Provides`] is the same in words. Built-in packs and descriptions are used that way.

mod built_in;
mod capabilities;
mod described;
pub(crate) mod http;
pub(crate) mod mqtt;
mod search;

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use sarita_arena::lang::SourceLocation;
use sarita_arena::lang::ast::ComponentKind;
use sarita_arena_wire::model::Exchange;
use sarita_arena_wire::{Failure, Protocol};

pub use built_in::{BUILT_IN, BuiltIn, HTTP, MQTT};
pub(crate) use capabilities::of as carrier_of;
pub use capabilities::{Capabilities, Pending, Probe, Reset, Unsolicited};
pub use described::Described;
pub use http::Clients;
pub use search::{SearchPath, VARIABLE};

use crate::LiveError;
use crate::env::EnvironmentFile;

/// What a pack can do for a run, each capability in words; `None` when it does not have it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Provides {
    /// A message that is answered.
    pub request_and_answer: Option<String>,
    /// A message sent without being asked for, and not answered.
    pub unsolicited: Option<String>,
    /// How to tell that a node is up.
    pub readiness: Option<String>,
    /// How to reset a node before a run.
    pub reset: Option<String>,
}

impl Provides {
    /// `capabilities` in words, with the pack's request and answer.
    fn new(request_and_answer: Option<String>, capabilities: &dyn Capabilities) -> Provides {
        Provides {
            request_and_answer,
            unsolicited: capabilities.unsolicited().map(|how| how.to_string()),
            readiness: capabilities.probe().map(Probe::text),
            reset: capabilities.reset().map(Reset::text),
        }
    }
}

/// One protocol.
#[derive(Debug)]
pub struct Pack {
    /// Its name, as `protocol:` writes it.
    pub name: String,
    /// What kind of pack it is, and where it comes from.
    pub source: Source,
    /// What it provides.
    pub provides: Provides,
}

/// The kinds of pack.
#[derive(Debug)]
pub enum Source {
    /// Compiled into the runner.
    BuiltIn(&'static BuiltIn),
    /// A description of a message format.
    Description {
        /// The `protocol.awire`.
        file: PathBuf,
        /// The checked description, or why it cannot be used.
        checked: Result<Box<Protocol>, Failure>,
        /// What it does for a run; `None` when it cannot be used.
        capabilities: Option<Described>,
    },
    /// An adapter that the environment declares.
    Adapter {
        /// Where its block is.
        location: SourceLocation,
        /// Whether it is already running elsewhere (`connect`), rather than started by Arena (`start`).
        remote: bool,
    },
}

/// The packs that are known.
#[derive(Debug, Default)]
pub struct Registry {
    packs: Vec<Pack>,
}

impl Registry {
    /// The protocols of this build.
    pub fn built_in() -> Registry {
        let mut registry = Registry::default();
        for pack in BUILT_IN.into_iter().filter(|pack| pack.built) {
            registry.register(Pack {
                name: pack.name.to_owned(),
                source: Source::BuiltIn(pack),
                provides: pack.provides(),
            });
        }
        registry
    }

    /// Adds a pack. Names may meet: [`Registry::clashes`] tells of it, and [`Registry::find`] refuses such a name.
    pub fn register(&mut self, pack: Pack) {
        self.packs.push(pack);
    }

    /// Adds the adapters that `file` declares.
    ///
    /// # Errors
    /// An adapter, in a build without the Cargo feature `adapter`.
    pub fn add_adapters(&mut self, file: &EnvironmentFile) -> Result<(), LiveError> {
        let components = file.environment.components.iter();
        for adapter in components.filter(|c| c.kind == ComponentKind::Adapter) {
            if !cfg!(feature = "adapter") {
                return Err(LiveError::NotInBuild {
                    subject: format!("{}: adapter {}", adapter.location, adapter.name.name()),
                    protocol: "adapter links",
                    feature: "adapter",
                });
            }
            self.register(Pack {
                name: adapter.name.name().to_owned(),
                source: Source::Adapter {
                    location: adapter.location.clone(),
                    remote: adapter.properties.contains_key("connect"),
                },
                provides: Provides {
                    request_and_answer: Some(
                        "requests and answers, as the adapter carries them".into(),
                    ),
                    unsolicited: Some("events, as the adapter carries them".into()),
                    readiness: Some("the adapter's `Ready`".into()),
                    reset: Some("`reset: true`, when the adapter offers it".into()),
                },
            });
        }
        Ok(())
    }

    /// Reads, checks and adds every description on `path`; one with mistakes is added with them.
    ///
    /// # Errors
    /// A folder that was asked for by name and cannot be read.
    pub fn add_descriptions(&mut self, path: &SearchPath) -> Result<(), LiveError> {
        for file in path.descriptions()? {
            self.register(described(file));
        }
        Ok(())
    }

    /// The packs, in the order they were added.
    pub fn packs(&self) -> &[Pack] {
        &self.packs
    }

    /// The pack called `name`, if there is one.
    ///
    /// # Errors
    /// Two packs with that name, with where both are.
    pub fn find(&self, name: &str) -> Result<Option<&Pack>, String> {
        let mut named = self.packs.iter().filter(|pack| pack.name == name);
        match (named.next(), named.next()) {
            (Some(one), Some(other)) => Err(clash(one, other)),
            (found, _) => Ok(found),
        }
    }

    /// Every name that cannot be used because two packs have it, or because a pack took that of a built-in protocol
    /// (also of one that this build lacks).
    pub fn clashes(&self) -> Vec<String> {
        let mut found = Vec::new();
        for (index, pack) in self.packs.iter().enumerate() {
            let earlier = self.packs.iter().take(index).find(|p| p.name == pack.name);
            let reserved = !matches!(pack.source, Source::BuiltIn(_))
                && BUILT_IN.iter().any(|b| b.name == pack.name);
            if let Some(earlier) = earlier {
                found.push(clash(earlier, pack));
            } else if reserved {
                found.push(format!(
                    "'{}' is the name of a built-in protocol: {} cannot have it",
                    pack.name,
                    pack.place()
                ));
            }
        }
        found
    }
}

impl Pack {
    /// What a run asks of it: `None` for an adapter, which does all of it itself, and for a description with mistakes.
    pub fn capabilities(&self) -> Option<&dyn Capabilities> {
        match &self.source {
            Source::BuiltIn(pack) => Some(pack.capabilities),
            Source::Description { capabilities, .. } => {
                capabilities.as_ref().map(|c| c as &dyn Capabilities)
            }
            Source::Adapter { .. } => None,
        }
    }

    /// Where it comes from, for messages: a description's folder, an adapter's place in the environment.
    pub fn place(&self) -> String {
        match &self.source {
            Source::BuiltIn(pack) => format!("this build (Cargo feature `{}`)", pack.feature),
            Source::Description { file, .. } => file.parent().unwrap_or(file).display().to_string(),
            Source::Adapter { location, .. } => location.to_string(),
        }
    }
}

fn clash(one: &Pack, other: &Pack) -> String {
    format!(
        "two protocol packs are called '{}': {} and {}",
        one.name,
        one.place(),
        other.place()
    )
}

/// The pack of the description in `file`. One with mistakes keeps the name in its `protocol` block when that can be
/// read, and otherwise goes by its folder's.
fn described(file: PathBuf) -> Pack {
    let checked = sarita_arena_wire::load(&file).map(Box::new);
    let (name, provides) = match &checked {
        Ok(protocol) => {
            let provides = Provides::new(request_and_answer(protocol), &Described::new(protocol));
            (protocol.name.clone(), provides)
        }
        Err(_) => {
            let folder = file.parent().and_then(Path::file_name);
            let folder = folder.map(|n| n.to_string_lossy().into_owned());
            let name = sarita_arena_wire::name_of(&file).or(folder);
            (name.unwrap_or_default(), Provides::default())
        }
    };
    let capabilities = checked.as_ref().ok().map(|p| Described::new(p));
    Pack {
        name,
        source: Source::Description {
            file,
            checked,
            capabilities,
        },
        provides,
    }
}

/// The request and the answer of a description, in words.
fn request_and_answer(protocol: &Protocol) -> Option<String> {
    let Exchange::RequestResponse {
        request,
        response,
        pair_by,
    } = &protocol.exchange
    else {
        return None;
    };
    let paired = pair_by
        .as_ref()
        .map_or(String::new(), |field| format!(", paired by '{field}'"));
    Some(format!("{request}, answered with {response}{paired}"))
}

/// The search path of an environment (or of none): `given` folders, [`VARIABLE`] of this process, and the usual places.
pub fn search_path(given: &[PathBuf], file: Option<&EnvironmentFile>) -> SearchPath {
    let variable: Option<OsString> = std::env::var_os(VARIABLE);
    SearchPath::new(given, variable.as_deref(), file.map(|f| f.base.as_path()))
}

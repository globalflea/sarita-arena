// Copyright (c) 2026 the Sarita project authors

//! `protocols [--protocols DIR]… [--env FILE] [--catalogue NAME [--filter TEXT]] [--json]`: the protocol packs a live run can name with `protocol:`, as the
//! live crate's registry knows them: built into this build, descriptions found on the search path, and with `--env` the
//! adapters that environment declares. With `--catalogue`: the messages of one described protocol with their fields.
//!
//! Exit codes: 0 every pack can be used, 1 a description with mistakes or two packs of one name, 2 a folder or an
//! environment that cannot be read, a name (`--catalogue`) that no description has, a build without live runs, or bad usage.

use crate::args::{Spec, UsageError, parse};

/// The options of `protocols`.
pub const SPEC: Spec = Spec {
    command: "protocols",
    values: &["--protocols", "--env", "--catalogue", "--filter"],
    flags: &["--json"],
};

/// Runs `protocols <args>`.
///
/// # Errors
/// An option the command does not take, or an argument that is no option.
pub fn run(args: &[String]) -> Result<u8, UsageError> {
    let parsed = parse(&SPEC, args)?;
    if let Some(extra) = parsed.positional.first() {
        let text = format!("unexpected argument for 'protocols': {extra}");
        return Err(UsageError::Arguments(text));
    }
    if parsed.value("--filter").is_some() && parsed.value("--catalogue").is_none() {
        let text = "'protocols': --filter needs --catalogue NAME".to_owned();
        return Err(UsageError::Arguments(text));
    }
    Ok(list(&parsed))
}

/// A virtual-only build binds no node to a protocol.
#[cfg(not(feature = "live"))]
fn list(_parsed: &crate::args::Parsed) -> u8 {
    crate::out::err(&format!("❌ protocols needs {}", crate::NO_LIVE));
    crate::EXIT_ERROR
}

#[cfg(feature = "live")]
use listing::list;

#[cfg(feature = "live")]
mod listing {
    use sarita_arena::lang::ast::ComponentKind;
    use sarita_arena_live::packs::{Capabilities, Described, Pack, Registry, Source, search_path};
    use sarita_arena_live::{EnvironmentFile, LiveError};
    use sarita_arena_wire::Protocol;
    use sarita_arena_wire::model::{Body, Transport};
    use serde_json::{Value, json};

    use crate::args::Parsed;
    use crate::catalogue_out;
    use crate::load::absolute;
    use crate::out::{display, err, out};
    use crate::{EXIT_ERROR, EXIT_FAILED, EXIT_PASSED};

    pub(super) fn list(parsed: &Parsed) -> u8 {
        let registry = match registry(parsed) {
            Ok(registry) => registry,
            Err(error) => {
                err(&format!("❌ {}", display(&error.to_string())));
                return EXIT_ERROR;
            }
        };
        if let Some(name) = parsed.value("--catalogue") {
            return catalogue_out::described(&registry, name, parsed);
        }
        let clashes: Vec<String> = registry.clashes().iter().map(|c| display(c)).collect();
        if parsed.flag("--json") {
            let packs: Vec<Value> = registry.packs().iter().map(as_json).collect();
            let document = json!({ "packs": packs, "problems": clashes });
            out(&serde_json::to_string_pretty(&document).unwrap_or_default());
        } else {
            for pack in registry.packs() {
                out(&as_text(pack));
            }
            for clash in &clashes {
                err(&format!("❌ {clash}"));
            }
        }
        if clashes.is_empty() && registry.packs().iter().all(usable) {
            EXIT_PASSED
        } else {
            EXIT_FAILED
        }
    }

    fn registry(parsed: &Parsed) -> Result<Registry, LiveError> {
        let environment = parsed
            .value("--env")
            .map(|file| EnvironmentFile::load(&absolute(file)))
            .transpose()?;
        let mut registry = Registry::built_in();
        if let Some(environment) = &environment {
            registry.add_adapters(environment)?;
        }
        let path = search_path(&parsed.paths("--protocols"), environment.as_ref());
        registry.add_descriptions(&path)?;
        Ok(registry)
    }

    fn usable(pack: &Pack) -> bool {
        !matches!(&pack.source, Source::Description { checked, .. } if checked.is_err())
    }

    fn transport(protocol: &Protocol) -> &'static str {
        match protocol.transport {
            Transport::Tcp => "tcp",
            Transport::Udp => "udp",
        }
    }

    fn messages(protocol: &Protocol) -> Vec<&str> {
        let messages = protocol.types.iter();
        messages
            .filter(|t| matches!(t.body, Body::Struct { message: true, .. }))
            .map(|t| t.name.as_str())
            .collect()
    }

    /// The kind in words, and where the pack comes from.
    fn origin(pack: &Pack) -> (&'static str, String) {
        match &pack.source {
            Source::BuiltIn(_) => ("built in", pack.place()),
            Source::Description { file, .. } => {
                ("description", display(&file.display().to_string()))
            }
            Source::Adapter { remote, .. } => {
                let how = if *remote { "connect" } else { "start" };
                ("adapter", format!("{} (`{how}`)", display(&pack.place())))
            }
        }
    }

    /// The settings of a pack that is no adapter, for each kind of component it carries.
    fn settings(pack: &Pack) -> Option<Vec<(&'static str, &'static [&'static str])>> {
        let (kinds, capabilities): (Vec<ComponentKind>, &dyn Capabilities) = match &pack.source {
            Source::BuiltIn(built) => {
                let kinds = built.binds.iter().map(|(kind, _)| *kind);
                (kinds.collect(), built.capabilities)
            }
            Source::Description {
                capabilities: Some(described),
                ..
            } => (vec![ComponentKind::Mock, ComponentKind::Uut], described),
            _ => return None,
        };
        let each = kinds.into_iter();
        let each = each.map(|kind| (kind.as_str(), capabilities.settings(kind)));
        Some(each.collect())
    }

    /// The settings in words.
    fn settings_text(pack: &Pack) -> String {
        let Some(settings) = settings(pack) else {
            return match &pack.source {
                Source::Adapter { .. } => {
                    "`config { }`, which the adapter checks, and `reset` on a uut"
                }
                _ => "none",
            }
            .to_owned();
        };
        let each = settings.iter().map(|(kind, names)| {
            if names.is_empty() {
                format!("{kind} (none)")
            } else {
                format!("{kind} (`{}`)", names.join("`, `"))
            }
        });
        each.collect::<Vec<_>>().join(", ")
    }

    fn as_text(pack: &Pack) -> String {
        let (kind, from) = origin(pack);
        let mut rows = vec![("from:", from.clone())];
        let mut state = "";
        match &pack.source {
            Source::BuiltIn(built) => {
                let carries = built.binds.iter().map(|(k, p)| format!("{k} (`{p}`)"));
                rows.push(("carries:", carries.collect::<Vec<_>>().join(", ")));
            }
            Source::Adapter { .. } => {
                rows.push((
                    "carries:",
                    format!("nodes with `protocol: \"{}\";`", pack.name),
                ));
            }
            Source::Description {
                checked,
                capabilities,
                ..
            } => match checked {
                Ok(protocol) => {
                    let messages = messages(protocol);
                    let messages = if messages.is_empty() {
                        "none".to_owned()
                    } else {
                        messages.join(", ")
                    };
                    if capabilities.as_ref().is_some_and(Described::carried) {
                        state = ", valid";
                        let carries = match protocol.transport {
                            Transport::Tcp => "mock (`listen`), uut (`url`)",
                            Transport::Udp => "mock (`listen`, `url`), uut (`url`, `listen`)",
                        };
                        rows.push(("carries:", carries.to_owned()));
                    } else {
                        state = ", valid (not usable in a run of this build)";
                    }
                    rows.push(("transport:", transport(protocol).to_owned()));
                    rows.push(("messages:", messages));
                }
                Err(_) => state = ", invalid",
            },
        }
        let provides = &pack.provides;
        if usable(pack) {
            rows.push(("settings:", settings_text(pack)));
            let words = |text: &Option<String>| text.clone().unwrap_or_else(|| "none".to_owned());
            rows.push(("request and answer:", words(&provides.request_and_answer)));
            rows.push(("unsolicited messages:", words(&provides.unsolicited)));
            rows.push(("readiness probe:", words(&provides.readiness)));
            rows.push(("reset:", words(&provides.reset)));
        }
        let mut lines = vec![format!("{}: {kind}{state}", pack.name)];
        lines.extend(
            rows.iter()
                .map(|(name, text)| format!("   {name:<22}{text}")),
        );
        if let Source::Description {
            checked: Err(failure),
            ..
        } = &pack.source
        {
            let report = display(&failure.report(&from));
            lines.extend(report.lines().map(|line| format!("   {line}")));
        }
        lines.join("\n")
    }

    fn as_json(pack: &Pack) -> Value {
        let (kind, from) = origin(pack);
        let provides = &pack.provides;
        let mut object = json!({
            "name": pack.name,
            "kind": kind,
            "from": from,
            "provides": {
                "requestAndAnswer": provides.request_and_answer,
                "unsolicitedMessages": provides.unsolicited,
                "readinessProbe": provides.readiness,
                "reset": provides.reset,
            },
        });
        if let Some(settings) = settings(pack) {
            let each = settings.iter();
            let each = each.map(|(kind, names)| ((*kind).to_owned(), json!(names)));
            object["settings"] = Value::Object(each.collect());
        }
        if let Source::Description { checked, .. } = &pack.source {
            object["valid"] = json!(checked.is_ok());
            match checked {
                Ok(protocol) => {
                    object["transport"] = json!(transport(protocol));
                    object["messages"] = json!(messages(protocol));
                }
                Err(failure) => {
                    let errors = failure.errors().iter();
                    let errors: Vec<String> = errors.map(|e| display(&e.to_string())).collect();
                    object["errors"] = if errors.is_empty() {
                        json!([display(&failure.to_string())])
                    } else {
                        json!(errors)
                    };
                }
            }
        }
        object
    }
}

// Copyright (c) 2026 the Sarita project authors

//! Command-line options: `<command> <file> [--name value | --flag]…`, as the Swift tool writes them.
//!
//! Hand-written rather than `clap`: the grammar is one positional file and `--name value` pairs per command; the
//! usage screen is Swift's text, kept verbatim; a first argument that is a scenario file means `run`; and every
//! error must be exit code 2 with a message naming the option. A table per command does all of that in one small
//! file, with no new dependency.

use std::collections::{BTreeMap, BTreeSet};

use sarita_arena::VirtualTime;
use sarita_arena::lang::Duration;
use thiserror::Error;

/// The options a command takes.
#[derive(Debug, Clone, Copy)]
pub struct Spec {
    /// The command's name, for messages.
    pub command: &'static str,
    /// Options followed by a value.
    pub values: &'static [&'static str],
    /// Options without a value.
    pub flags: &'static [&'static str],
}

/// Bad command-line input: always exit code 2.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum UsageError {
    /// An option the command does not take.
    #[error("Unknown option for '{command}': {option}")]
    UnknownOption {
        /// The command.
        command: &'static str,
        /// The option as written.
        option: String,
    },
    /// An option without its value.
    #[error("Missing value for {option} of '{command}'")]
    MissingValue {
        /// The command.
        command: &'static str,
        /// The option.
        option: &'static str,
    },
    /// A value that does not fit its option.
    #[error("Invalid value for {option}: '{value}' ({expected})")]
    InvalidValue {
        /// The option.
        option: &'static str,
        /// The value as written.
        value: String,
        /// What it should be.
        expected: String,
    },
    /// A second positional argument, or none where one is needed.
    #[error("{0}")]
    Arguments(String),
}

/// A command's parsed arguments: the positional ones in order, the options by name (the last one written wins,
/// except where a command reads [`Parsed::all`]).
#[derive(Debug, Clone, Default)]
pub struct Parsed {
    /// Positional arguments.
    pub positional: Vec<String>,
    values: BTreeMap<&'static str, Vec<String>>,
    flags: BTreeSet<&'static str>,
}

/// Parses `args` (after the command) against `spec`. A value that is itself an option of the command counts as
/// missing (`--junit --seed 3`), so a forgotten value never swallows the next option.
pub fn parse(spec: &Spec, args: &[String]) -> Result<Parsed, UsageError> {
    let mut parsed = Parsed::default();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        if let Some(&flag) = spec.flags.iter().find(|f| **f == arg) {
            parsed.flags.insert(flag);
        } else if let Some(&option) = spec.values.iter().find(|o| **o == arg) {
            let value = rest
                .next()
                .filter(|v| !spec.values.contains(&v.as_str()) && !spec.flags.contains(&v.as_str()))
                .ok_or(UsageError::MissingValue {
                    command: spec.command,
                    option,
                })?;
            parsed.values.entry(option).or_default().push(value.clone());
        } else if arg.starts_with('-') && arg.len() > 1 {
            return Err(UsageError::UnknownOption {
                command: spec.command,
                option: arg.clone(),
            });
        } else {
            parsed.positional.push(arg.clone());
        }
    }
    Ok(parsed)
}

impl Parsed {
    /// The value of `option`, if given.
    pub fn value(&self, option: &str) -> Option<&str> {
        self.values.get(option)?.last().map(String::as_str)
    }

    /// Every value of a repeatable `option`, in the order written.
    pub fn all(&self, option: &str) -> &[String] {
        self.values.get(option).map_or(&[], Vec::as_slice)
    }

    /// [`Parsed::all`] as paths, against the working directory.
    pub fn paths(&self, option: &str) -> Vec<std::path::PathBuf> {
        let absolute = |path: &String| crate::load::absolute(path);
        self.all(option).iter().map(absolute).collect()
    }

    /// Whether `flag` was given.
    pub fn flag(&self, flag: &str) -> bool {
        self.flags.contains(flag)
    }

    /// The one positional argument (`what` names it in the message when it is missing).
    pub fn single(&self, command: &str, what: &str) -> Result<&str, UsageError> {
        match self.positional.as_slice() {
            [one] => Ok(one),
            [] => Err(UsageError::Arguments(format!(
                "missing {what} for '{command}'"
            ))),
            [_, extra, ..] => Err(UsageError::Arguments(format!(
                "unexpected argument for '{command}': {extra}"
            ))),
        }
    }

    /// `option` parsed as a number of type `T` (`expected` describes it), or `default`.
    pub fn number<T: std::str::FromStr + Copy>(
        &self,
        option: &'static str,
        default: T,
        expected: &str,
        valid: impl Fn(T) -> bool,
    ) -> Result<T, UsageError> {
        let Some(text) = self.value(option) else {
            return Ok(default);
        };
        text.parse::<T>()
            .ok()
            .filter(|n| valid(*n))
            .ok_or_else(|| invalid(option, text, expected))
    }

    /// `option` as a seed (any 64-bit unsigned number), or `default`.
    pub fn seed(&self, option: &'static str, default: u64) -> Result<u64, UsageError> {
        self.number(
            option,
            default,
            "a whole number from 0 to 18446744073709551615",
            |_| true,
        )
    }

    /// `--max-duration` (or another duration option), or `default`: `250us`, `500ms`, `1.5s`, `2m`, at most
    /// 10 000 000 s.
    pub fn duration(
        &self,
        option: &'static str,
        default: VirtualTime,
    ) -> Result<VirtualTime, UsageError> {
        let Some(text) = self.value(option) else {
            return Ok(default);
        };
        Duration::parse_text(text, true)
            .map(Duration::to_virtual_time)
            .ok_or_else(|| {
                invalid(
                    option,
                    text,
                    "a duration such as 500ms, 30s or 2m, at most about 115 days",
                )
            })
    }
}

/// An `InvalidValue` error.
pub fn invalid(option: &'static str, value: &str, expected: &str) -> UsageError {
    UsageError::InvalidValue {
        option,
        value: value.to_owned(),
        expected: expected.to_owned(),
    }
}

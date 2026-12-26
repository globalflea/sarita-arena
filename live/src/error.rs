// Copyright (c) 2026 the Sarita project authors

//! The errors of live runs: an environment that does not fit the scenario, a value that cannot be used, and a
//! real system, listener or broker that could not be reached or started. Each carries where it comes from (the
//! environment's source location, or the node and address involved), with the Swift tool's wording.

use sarita_arena::lang::SourceLocation;
use thiserror::Error;

/// A live run (or suite) that cannot start or go on.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum LiveError {
    /// An environment file that cannot be read or parsed.
    #[error("{0}")]
    Load(String),
    /// A `uut` or `proxy` names a node the scenario does not have (or a mock).
    #[error("{1}: '{0}' is not a node of the scenario")]
    UnknownNode(String, SourceLocation),
    /// A `real` component names a node of the scenario: `real` only documents a system the scenario does not model,
    /// so the node would be left unbound.
    #[error(
        "{1}: real {0}: '{0}' is a node of the scenario, but a `real` component only documents a system the scenario \
         does not model (to reach the node at a URL, declare it `uut {0} {{ protocol: \"http\"; url: …; }}`)"
    )]
    RealIsANode(String, SourceLocation),
    /// A `mock` names a mock the scenario does not have.
    #[error("{1}: '{0}' is not a mock of the scenario")]
    NotAMock(String, SourceLocation),
    /// A required property is missing.
    #[error("{location}: {component} needs '{property}'")]
    Missing {
        /// The property.
        property: String,
        /// The component's name.
        component: String,
        /// Where the component is.
        location: SourceLocation,
    },
    /// A property's value cannot be used.
    #[error("{location}: invalid {property} '{value}'")]
    InvalidValue {
        /// The property.
        property: String,
        /// The value as written.
        value: String,
        /// Where the component is.
        location: SourceLocation,
    },
    /// A `tls { }` block that cannot be used (where it is, what it holds, a file it names).
    #[error("{1}: {0}")]
    Tls(String, SourceLocation),
    /// `${NAME}` names nothing known.
    #[error("{1}: cannot resolve ${{{0}}}")]
    Unresolved(String, SourceLocation),
    /// A listener could not bind its address.
    #[error("cannot listen on {0}: {1}")]
    Listen(String, String),
    /// A listener stopped unexpectedly.
    #[error("the mock listener on {0} stopped")]
    ListenerStopped(String),
    /// A real node did not answer its `ready` check in time (or exited first).
    #[error("{0} did not become ready: {1}")]
    NotReady(String, String),
    /// A real node's `reset` failed.
    #[error("reset of {0} failed: {1}")]
    ResetFailed(String, String),
    /// A real node's `start` command could not be run.
    #[error("could not start {0}: {1}")]
    LaunchFailed(String, String),
    /// An MQTT mock could not connect to its broker.
    #[error("MQTT mock {0} could not connect to {1}")]
    Mqtt(String, String),
    /// The live runtime could not be created.
    #[error("cannot start the live runtime: {0}")]
    Runtime(String),
    /// An `adapter` block, or a node bound to one, that cannot be used (the component and what is wrong).
    #[error("{1}: {0}")]
    Adapter(String, SourceLocation),
    /// A `uut` the scenario cannot stop or start as written (`exit`, `stop`, `startAgain`, `chaos crash|stop|start`).
    #[error("{1}: {0}")]
    Uut(String, SourceLocation),
    /// A scenario's `shell` or `http` action that cannot run in this environment.
    #[error("{1}: {0}")]
    Action(String, SourceLocation),
    /// A component's `protocol:` that names no usable protocol pack, contradicts the component's other properties, or is
    /// missing; also an old property that `protocol:` replaced.
    #[error("{1}: {0}")]
    Protocol(String, SourceLocation),
    /// An adapter could not be started, reached or brought to `Ready`, or broke the protocol before the run.
    #[error("adapter {adapter}: {problem}")]
    AdapterLink {
        /// The adapter's name.
        adapter: String,
        /// What went wrong (the adapter's own reason, where it gave one).
        problem: String,
    },
    /// Something in the environment or suite needs a protocol this build was made without.
    #[error("{subject} needs {}", LiveError::not_in_build(protocol, feature))]
    NotInBuild {
        /// What needs it, with its location: `env.arena:3:5: mock Dev[*]`.
        subject: String,
        /// `HTTP`, `MQTT` or `adapter links`.
        protocol: &'static str,
        /// The Cargo feature that brings it: `http`, `mqtt` or `adapter`.
        feature: &'static str,
    },
}

impl LiveError {
    /// `HTTP, which is not in this build of sarita-arena-runner (built without the Cargo feature `http`)`.
    pub fn not_in_build(protocol: &str, feature: &str) -> String {
        format!(
            "{protocol}, which is not in this build of sarita-arena-runner (built without the Cargo feature `{feature}`)"
        )
    }
}

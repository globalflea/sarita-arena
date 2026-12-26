// Copyright (c) 2026 the Sarita project authors

//! The scenario language (`.arena` files): tokens, lexer, syntax tree, parser, printer, import resolver and
//! static analyzer.
//!
//! A typical load: [`ImportResolver::resolve_file`] reads a scenario and everything it imports into one
//! [`Scenario`], then [`analyze`] checks it and returns warnings (or every error found).
//!
//! ```
//! use sarita_arena::lang::{analyze, parse_scenario, print_scenario};
//!
//! let source = r#"scenario "S" { topology { node A: "a"; } rule R { at 0ms then log "hi"; } }"#;
//! let scenario = parse_scenario(source, "s.arena")?;
//! assert!(analyze(&scenario).is_ok());
//! assert_eq!(parse_scenario(&print_scenario(&scenario), "s.arena")?, scenario);
//! # Ok::<(), sarita_arena::lang::SyntaxError>(())
//! ```

mod analyzer;
pub mod ast;
mod duration;
mod error;
mod lexer;
mod parser;
mod printer;
mod resolver;
mod source_map;
pub mod token;

pub use analyzer::{
    AnalysisError, AnalysisErrorKind, AnalysisErrors, Warning, WarningKind, analyze,
    barrier_guard_warnings, check_semantics, shared_warnings,
};
pub use ast::{Barrier, Invariant, Rule, Scenario, Timeline, Trigger};
pub use duration::Duration;
pub use error::{Position, SourceLocation, SyntaxError, SyntaxErrorKind};
pub use lexer::{contains_comments, tokenize};
pub use parser::{
    ArenaFile, LostComment, LostCommentKind, MAX_BLOCK_DEPTH, MAX_EXPRESSION_DEPTH,
    MAX_EXPRESSION_NESTING, first_lost_comment, parse_environment, parse_expression, parse_file,
    parse_scenario, parse_suite,
};
pub use printer::{
    describe_expectation, invariant_text, literal_text, path_text, print_action, print_environment,
    print_expectation, print_expression, print_file, print_rule, print_scenario, print_suite,
    quoted,
};
pub use resolver::{ImportResolver, LoadError, MAX_IMPORT_DEPTH};
pub use source_map::{SourceMap, SourcePath};

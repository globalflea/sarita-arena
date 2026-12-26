// Copyright (c) 2026 the Sarita project authors

//! Scenario files: the top level, `scenario` blocks, rules, barriers, timelines and invariants.

use super::Parser;
use crate::lang::ast::{
    Barrier, DEFAULT_AGENDA, Expr, Invariant, Rule, Scenario, Timeline, Trigger,
};
use crate::lang::error::{SyntaxError, SyntaxErrorKind};
use crate::lang::printer::invariant_text;
use crate::lang::source_map::SourcePath;
use crate::lang::token::{Keyword, TokenKind};

impl Parser<'_> {
    /// A whole scenario file or fragment.
    pub(super) fn scenario_file(&mut self) -> Result<Scenario, SyntaxError> {
        let mut scenario = Scenario::default();
        while !self.at_end() {
            if self.eat_keyword(Keyword::Import) || self.eat_keyword(Keyword::Include) {
                let at = self.location(self.previous_position());
                let path = self.expect_string("string path for import")?;
                self.source_map.record(SourcePath::Import(path.clone()), at);
                scenario.imports.push(path);
                self.eat(&TokenKind::Semicolon);
            } else if self.eat_keyword(Keyword::Scenario) {
                if scenario.documentation.is_none() {
                    scenario.documentation = self.declared_documentation();
                }
                scenario.name = self.expect_string("scenario name string")?;
                self.expect(&TokenKind::LBrace, "'{' opening scenario body")?;
                while *self.peek() != TokenKind::RBrace && !self.at_end() {
                    self.scenario_member(&mut scenario)?;
                }
                self.expect(&TokenKind::RBrace, "'}' closing scenario body")?;
            } else if !self.shared_member(&mut scenario)? {
                return Err(self.unexpected(
                    "top-level declaration (import, scenario, topology, role, barrier, rule, invariants)",
                ));
            }
        }
        scenario.source_map = std::mem::take(&mut self.source_map);
        Ok(scenario)
    }

    fn scenario_member(&mut self, scenario: &mut Scenario) -> Result<(), SyntaxError> {
        if self.eat_keyword(Keyword::Description) {
            self.expect(&TokenKind::Colon, "':' after description")?;
            scenario.description = self.expect_string("description string")?;
            self.eat(&TokenKind::Semicolon);
        } else if self.eat_keyword(Keyword::Timeline) {
            scenario.timeline = Some(self.timeline()?);
        } else if !self.shared_member(scenario)? {
            return Err(self.unexpected(
                "scenario member (description, topology, role, barrier, timeline, rule, invariants)",
            ));
        }
        Ok(())
    }

    /// Declarations allowed both at the top level and inside `scenario`; `false` if the next token starts none.
    fn shared_member(&mut self, scenario: &mut Scenario) -> Result<bool, SyntaxError> {
        if self.eat_keyword(Keyword::Topology) {
            self.topology(&mut scenario.topology)?;
        } else if self.eat_keyword(Keyword::Role) {
            let role = self.role()?;
            scenario.topology.roles.push(role);
        } else if self.eat_keyword(Keyword::Barrier) {
            scenario.barriers.push(self.barrier()?);
        } else if self.eat_keyword(Keyword::Rule) {
            scenario.rules.push(self.rule()?);
        } else if self.eat_keyword(Keyword::Invariants) {
            let members = self.invariants()?;
            scenario.invariants.extend(members);
        } else if !self.eat(&TokenKind::Semicolon) {
            return Ok(false);
        }
        Ok(true)
    }

    /// After `rule`: `Name ["description"] [agenda "A"] [salience [-]N] { trigger then actions }`.
    pub(super) fn rule(&mut self) -> Result<Rule, SyntaxError> {
        let documentation = self.declared_documentation();
        let rule_position = self.previous_position();
        let name = self.expect_identifier("rule identifier")?;
        let role = self.current_role.clone();
        let location = self.location(rule_position);
        self.source_map
            .record(SourcePath::rule(role.as_deref(), &name), location);
        let mut description = String::new();
        if let TokenKind::Str(text) = self.peek() {
            description = text.clone();
            self.advance();
        }
        let mut agenda = DEFAULT_AGENDA.to_owned();
        if self.eat_keyword(Keyword::Agenda) {
            agenda = self.expect_string("agenda name string")?;
        }
        let mut salience = 0;
        if self.eat_keyword(Keyword::Salience) {
            let negative = self.eat(&TokenKind::Minus);
            let TokenKind::Integer(value) = *self.peek() else {
                return Err(self.unexpected("integer salience"));
            };
            self.advance();
            // Integer literals are never negative, so negation cannot overflow.
            salience = if negative { -value } else { value };
        }
        self.expect(&TokenKind::LBrace, "'{' opening rule body")?;
        let trigger = self.trigger(&name)?;
        self.expect_keyword(Keyword::Then, "'then' keyword")?;
        let mut actions = Vec::new();
        while *self.peek() != TokenKind::RBrace && !self.at_end() {
            let path = SourcePath::action(role.as_deref(), &name, vec![actions.len()]);
            actions.push(self.action(path)?);
        }
        self.expect(&TokenKind::RBrace, "'}' closing rule body")?;
        Ok(Rule {
            name,
            description,
            agenda,
            salience,
            trigger,
            actions,
            documentation,
        })
    }

    fn trigger(&mut self, rule: &str) -> Result<Trigger, SyntaxError> {
        if self.eat_keyword(Keyword::At) {
            let time = self.expect_duration("time after 'at'")?;
            let guard = self.guard()?;
            Ok(Trigger::At { time, guard })
        } else if self.eat_keyword(Keyword::Every) {
            let position = self.position();
            let period = self.expect_duration("period after 'every'")?;
            if period.as_micros() == 0 {
                return Err(self.invalid_property(
                    position,
                    "every",
                    format!("rule {rule} (period must be greater than zero)"),
                ));
            }
            let guard = self.guard()?;
            Ok(Trigger::Every { period, guard })
        } else {
            self.expect_keyword(Keyword::When, "'when', 'at' or 'every'")?;
            Ok(Trigger::When(self.expression()?))
        }
    }

    fn guard(&mut self) -> Result<Option<Expr>, SyntaxError> {
        if self.eat_keyword(Keyword::When) {
            self.expression().map(Some)
        } else {
            Ok(None)
        }
    }

    /// After `barrier`: `"name" requires [A, B] timeout d [{ validate: expr; }]`.
    pub(super) fn barrier(&mut self) -> Result<Barrier, SyntaxError> {
        let documentation = self.declared_documentation();
        let barrier_position = self.previous_position();
        let name = self.expect_string("barrier name string")?;
        let location = self.location(barrier_position);
        self.source_map
            .record(SourcePath::Barrier(name.clone()), location);
        self.expect_keyword(Keyword::Requires, "'requires' in barrier")?;
        let participants = self.name_list("barrier participant list")?;
        self.expect_keyword(Keyword::Timeout, "'timeout' keyword")?;
        let timeout = self.expect_duration("timeout duration")?;
        let mut guard = None;
        if self.eat(&TokenKind::LBrace) {
            self.expect_keyword(Keyword::Validate, "'validate' in barrier body")?;
            self.expect(&TokenKind::Colon, "':' after validate")?;
            guard = Some(self.expression()?);
            self.eat(&TokenKind::Semicolon);
            self.expect(&TokenKind::RBrace, "'}' closing barrier body")?;
        }
        self.eat(&TokenKind::Semicolon);
        Ok(Barrier {
            name,
            participants,
            timeout,
            guard,
            documentation,
        })
    }

    fn timeline(&mut self) -> Result<Timeline, SyntaxError> {
        self.expect(&TokenKind::LBrace, "'{' opening timeline")?;
        let mut timeline = Timeline::default();
        while *self.peek() != TokenKind::RBrace && !self.at_end() {
            if self.eat_keyword(Keyword::Tempo) {
                timeline.tempo = Some(self.expect_duration("tempo duration")?);
                self.eat(&TokenKind::Semicolon);
            } else if self.eat_keyword(Keyword::Storyline) {
                let actor = self.expect_identifier("storyline actor")?;
                self.expect(&TokenKind::Colon, "':' after storyline actor")?;
                let grid = match self.peek() {
                    TokenKind::Str(grid) | TokenKind::Identifier(grid) => grid.clone(),
                    _ => return Err(self.unexpected("storyline grid string")),
                };
                self.advance();
                timeline.storylines.insert(actor, grid);
                self.eat(&TokenKind::Semicolon);
            } else if self.at_keyword(Keyword::Scene) {
                let position = self.position();
                return Err(self.error_at(
                    position,
                    SyntaxErrorKind::Unsupported("'scene … entails' inside timeline".into()),
                ));
            } else if !self.eat(&TokenKind::Semicolon) {
                return Err(self.unexpected("timeline member (tempo, storyline)"));
            }
        }
        self.expect(&TokenKind::RBrace, "'}' closing timeline")?;
        Ok(timeline)
    }

    /// After `invariants` (or a `scoped` header): `{ members }`.
    pub(super) fn invariants(&mut self) -> Result<Vec<Invariant>, SyntaxError> {
        self.expect(&TokenKind::LBrace, "'{' opening invariants")?;
        let mut members = Vec::new();
        while *self.peek() != TokenKind::RBrace && !self.at_end() {
            let position = self.position();
            if self.eat(&TokenKind::Semicolon) {
                continue;
            }
            let documentation = self.documentation();
            let member = self.invariant()?;
            let location = self.location(position);
            self.source_map
                .record(SourcePath::Invariant(invariant_text(&member)), location);
            members.push(member.with_documentation(documentation));
        }
        self.expect(&TokenKind::RBrace, "'}' closing invariants")?;
        Ok(members)
    }

    fn invariant(&mut self) -> Result<Invariant, SyntaxError> {
        if self.eat_keyword(Keyword::Always) {
            let condition = self.expression()?;
            self.eat(&TokenKind::Semicolon);
            Ok(Invariant::Always(condition))
        } else if self.eat_keyword(Keyword::Response) {
            self.expect_keyword(Keyword::Trigger, "'trigger:'")?;
            self.expect(&TokenKind::Colon, "':' after trigger")?;
            let trigger = self.parenthesized("trigger")?;
            self.eat(&TokenKind::Comma);
            self.expect_keyword(Keyword::Response, "'response:'")?;
            self.expect(&TokenKind::Colon, "':' after response")?;
            let response = self.parenthesized("response")?;
            self.eat(&TokenKind::Comma);
            self.expect_keyword(Keyword::Within, "'within:'")?;
            self.expect(&TokenKind::Colon, "':' after within")?;
            let within = self.expect_duration("response deadline")?;
            self.eat(&TokenKind::Semicolon);
            Ok(Invariant::Response {
                trigger,
                response,
                within,
            })
        } else if self.eat_keyword(Keyword::Eventually) {
            self.expect_keyword(Keyword::Within, "'within' after eventually")?;
            let within = self.expect_duration("eventually deadline")?;
            self.expect(&TokenKind::Colon, "':' after deadline")?;
            let condition = self.parenthesized("condition")?;
            self.eat(&TokenKind::Semicolon);
            Ok(Invariant::Eventually { within, condition })
        } else if self.eat_keyword(Keyword::Scoped) {
            self.expect(&TokenKind::LParen, "'(' after scoped")?;
            let _ = self.eat_keyword(Keyword::Scene) || self.eat_keyword(Keyword::Phase);
            self.expect(&TokenKind::Colon, "':' in scoped header")?;
            let scene = self.expect_string("scene name string")?;
            self.expect(&TokenKind::RParen, "')' closing scoped header")?;
            let invariants = self.in_block(Self::invariants)?;
            Ok(Invariant::Scoped { scene, invariants })
        } else {
            Err(self.unexpected("invariant (always, response, eventually, scoped)"))
        }
    }

    /// `( expr )` with Swift's messages (`'(' opening trigger`, `')' closing trigger`).
    fn parenthesized(&mut self, what: &str) -> Result<Expr, SyntaxError> {
        self.expect(&TokenKind::LParen, &format!("'(' opening {what}"))?;
        let expr = self.expression()?;
        self.expect(&TokenKind::RParen, &format!("')' closing {what}"))?;
        Ok(expr)
    }
}

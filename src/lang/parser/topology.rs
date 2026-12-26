// Copyright (c) 2026 the Sarita project authors

//! Topology blocks, roles and mocks.

use super::Parser;
use super::properties::{Property, literal_text};
use crate::lang::Duration;
use crate::lang::ast::{Cast, Endpoint, Link, Mesh, Node, Properties, Topology};
use crate::lang::error::SyntaxError;
use crate::lang::source_map::SourcePath;
use crate::lang::token::{Keyword, TokenKind};

/// The most instances a mock template may declare.
pub(super) const MAX_MOCK_INSTANCES: u64 = 10_000;

pub(super) fn text_map(properties: Vec<Property>) -> Properties {
    properties
        .into_iter()
        .map(|p| (p.name, literal_text(&p.value)))
        .collect()
}

impl Parser<'_> {
    /// After `topology`: `{ role | mock | node | cast | link | mesh | ; }`.
    pub(super) fn topology(&mut self, topology: &mut Topology) -> Result<(), SyntaxError> {
        self.expect(&TokenKind::LBrace, "'{' opening topology")?;
        while *self.peek() != TokenKind::RBrace && !self.at_end() {
            if self.eat_keyword(Keyword::Role) {
                let role = self.role()?;
                topology.roles.push(role);
            } else if self.eat_keyword(Keyword::Mock) {
                topology.mocks.push(self.mock()?);
            } else if self.eat_keyword(Keyword::Node) {
                topology.nodes.push(self.node()?);
            } else if self.eat_keyword(Keyword::Cast) {
                topology.casts.push(self.cast()?);
            } else if self.eat_keyword(Keyword::Link) {
                topology.links.push(self.link()?);
            } else if self.eat_keyword(Keyword::Mesh) {
                topology.meshes.push(self.mesh()?);
            } else if !self.eat(&TokenKind::Semicolon) {
                return Err(self.unexpected("topology member (role, node, cast, link, mesh)"));
            }
        }
        self.expect(&TokenKind::RBrace, "'}' closing topology")
    }

    pub(super) fn optional_properties(
        &mut self,
        open: TokenKind,
        close: TokenKind,
        context: &str,
    ) -> Result<Vec<Property>, SyntaxError> {
        if *self.peek() == open {
            self.properties(&open, &close, context)
        } else {
            Ok(Vec::new())
        }
    }

    fn node(&mut self) -> Result<Node, SyntaxError> {
        let documentation = self.declared_documentation();
        let at = self.location(self.previous_position());
        let name = self.expect_identifier("node name")?;
        self.source_map.record(SourcePath::Node(name.clone()), at);
        self.expect(&TokenKind::Colon, "':' after node name")?;
        let role_type = match self.peek() {
            TokenKind::Str(text) | TokenKind::Identifier(text) => text.clone(),
            _ => return Err(self.unexpected("node role type (string or identifier)")),
        };
        self.advance();
        let properties = text_map(self.optional_properties(
            TokenKind::LBracket,
            TokenKind::RBracket,
            "node property list",
        )?);
        self.eat(&TokenKind::Semicolon);
        Ok(Node {
            name,
            role_type,
            properties,
            documentation,
        })
    }

    /// `cast Actor plays Role(args)`; `as` is accepted for `plays`.
    fn cast(&mut self) -> Result<Cast, SyntaxError> {
        let documentation = self.declared_documentation();
        let at = self.location(self.previous_position());
        let actor = self.expect_identifier("actor name")?;
        self.source_map.record(SourcePath::Cast(actor.clone()), at);
        if !self.eat_keyword(Keyword::Plays) && !self.take_word("as") {
            return Err(self.unexpected("'plays' or 'as' after actor name"));
        }
        let role = self.expect_identifier("role name")?;
        let arguments = text_map(self.optional_properties(
            TokenKind::LParen,
            TokenKind::RParen,
            "cast argument list",
        )?);
        self.eat(&TokenKind::Semicolon);
        Ok(Cast {
            actor,
            role,
            arguments,
            documentation,
        })
    }

    fn link(&mut self) -> Result<Link, SyntaxError> {
        let documentation = self.declared_documentation();
        let at = self.location(self.previous_position());
        let a = self.endpoint("link node A")?;
        self.expect(&TokenKind::BidirectionalLink, "'<->' between link nodes")?;
        let b = self.endpoint("link node B")?;
        self.source_map.record(SourcePath::link(&a, &b), at);
        let mut link = Link {
            a,
            b,
            latency: Duration::ZERO,
            loss: None,
            jitter: Duration::ZERO,
            documentation,
        };
        for property in self.optional_properties(
            TokenKind::LBracket,
            TokenKind::RBracket,
            "link property list",
        )? {
            match property.name.as_str() {
                "latency" => link.latency = self.duration_value(&property, "link")?,
                "jitter" => link.jitter = self.duration_value(&property, "link")?,
                "loss" | "dropRate" => link.loss = Some(self.probability_value(&property, "link")?),
                _ => return Err(self.invalid_property(property.position, property.name, "link")),
            }
        }
        self.eat(&TokenKind::Semicolon);
        Ok(link)
    }

    fn mesh(&mut self) -> Result<Mesh, SyntaxError> {
        let documentation = self.declared_documentation();
        let at = self.location(self.previous_position());
        let nodes = self.name_list("mesh node list")?;
        self.source_map.record(SourcePath::mesh(&nodes), at);
        let mut mesh = Mesh {
            nodes,
            latency: Duration::ZERO,
            jitter: Duration::ZERO,
            documentation,
        };
        for property in self.optional_properties(
            TokenKind::LBracket,
            TokenKind::RBracket,
            "mesh property list",
        )? {
            match property.name.as_str() {
                "latency" => mesh.latency = self.duration_value(&property, "mesh")?,
                "jitter" => mesh.jitter = self.duration_value(&property, "mesh")?,
                _ => return Err(self.invalid_property(property.position, property.name, "mesh")),
            }
        }
        self.eat(&TokenKind::Semicolon);
        Ok(mesh)
    }

    fn duration_value(&self, property: &Property, context: &str) -> Result<Duration, SyntaxError> {
        match property.value {
            TokenKind::Duration(d) => Ok(d),
            _ => Err(self.invalid_property(
                property.position,
                &property.name,
                format!("{context} (expected a duration)"),
            )),
        }
    }

    fn probability_value(&self, property: &Property, context: &str) -> Result<f64, SyntaxError> {
        let value = match property.value {
            TokenKind::Real(r) => r,
            TokenKind::Integer(i) => i as f64,
            _ => {
                return Err(self.invalid_property(
                    property.position,
                    &property.name,
                    format!("{context} (expected a number)"),
                ));
            }
        };
        if !(0.0..=1.0).contains(&value) {
            return Err(self.invalid_property(
                property.position,
                &property.name,
                format!("{context} (must be between 0 and 1)"),
            ));
        }
        Ok(value)
    }

    /// A node name, or `Template[*]`. A `[` not followed by `*` is left for a property list.
    pub(super) fn endpoint(&mut self, what: &str) -> Result<Endpoint, SyntaxError> {
        let name = self.expect_identifier(what)?;
        if !(*self.peek() == TokenKind::LBracket && *self.peek_next() == TokenKind::Star) {
            return Ok(Endpoint::Node(name));
        }
        self.advance();
        self.advance();
        self.expect(&TokenKind::RBracket, &format!("']' in '{name}[*]'"))?;
        Ok(Endpoint::Template(name))
    }
}

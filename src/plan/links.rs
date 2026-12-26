// Copyright (c) 2026 the Sarita project authors

//! The network of a plan: link properties per pair of nodes, including links written with mock templates
//! (`link Service <-> Device[*]`). Template links are kept as written and matched when a message is routed, so a
//! template with 10 000 instances and `T[*] <-> T[*]` costs one entry, not 10^8 links.

use sarita_sim::{ChoiceError, ChoiceOracle, LinkProperties, Routing, VirtualMesh};

use crate::VirtualTime;
use crate::lang::ast::Endpoint;
use crate::mock::MockPlan;

/// A declared link, as written.
#[derive(Debug, Clone, PartialEq)]
pub struct DeclaredLink {
    /// One end.
    pub a: Endpoint,
    /// The other end.
    pub b: Endpoint,
    /// Latency, jitter and loss.
    pub properties: LinkProperties,
}

/// Link properties for every pair of nodes.
#[derive(Debug, Clone)]
pub struct Links {
    /// Meshes, links between plain nodes, and the default link.
    pub mesh: VirtualMesh,
    /// Every declared link in order, kept when some link names a template (empty otherwise).
    pub declared: Vec<DeclaredLink>,
}

impl Links {
    /// The properties of the link from `from` to `to`: the last declared link between them (a template end
    /// matching any of its instances), else what the meshes or the default give. Swift expands templates into one
    /// link per pair, in declaration order, after the meshes; the last one written wins, as here.
    pub fn properties(&self, mocks: &MockPlan, from: &str, to: &str) -> LinkProperties {
        let found = self.declared.iter().rev().find(|link| {
            (mocks.matches(&link.a, from) && mocks.matches(&link.b, to))
                || (mocks.matches(&link.a, to) && mocks.matches(&link.b, from))
        });
        found.map_or_else(|| self.mesh.link(from, to), |link| link.properties)
    }

    /// Routes a message sent at `sent_at`, drawing exactly as `VirtualMesh::route` does.
    pub fn route(
        &self,
        mocks: &MockPlan,
        from: &str,
        to: &str,
        sent_at: VirtualTime,
        oracle: &mut dyn ChoiceOracle,
    ) -> Result<Routing, ChoiceError> {
        if self.declared.is_empty() {
            return self.mesh.route(from, to, sent_at, oracle);
        }
        VirtualMesh::new(self.properties(mocks, from, to)).route(from, to, sent_at, oracle)
    }
}

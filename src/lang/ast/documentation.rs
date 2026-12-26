// Copyright (c) 2026 the Sarita project authors

//! The documentation text of the syntax-tree nodes that hold it in a way of their own: checks (a field of two kinds
//! of action) and invariants (a wrapper, so that an undocumented invariant is what it always was).

use super::{Action, Invariant};

impl Action {
    /// The documentation comment of a check (`assert`, `expect`, `require`); other actions have none.
    pub fn documentation(&self) -> Option<&str> {
        match self {
            Action::Assert { documentation, .. } | Action::Expect { documentation, .. } => {
                documentation.as_deref()
            }
            _ => None,
        }
    }

    /// Whether this action, or one inside its `after` block, is documented.
    pub(crate) fn has_documentation(&self) -> bool {
        match self {
            Action::After { actions, .. } => actions.iter().any(Action::has_documentation),
            _ => self.documentation().is_some(),
        }
    }
}

impl Invariant {
    /// This invariant with `documentation`, if there is any.
    pub fn with_documentation(self, documentation: Option<String>) -> Invariant {
        match documentation {
            None => self,
            Some(documentation) => Invariant::Documented {
                documentation,
                invariant: Box::new(self),
            },
        }
    }

    /// The invariant's documentation comment.
    pub fn documentation(&self) -> Option<&str> {
        match self {
            Invariant::Documented { documentation, .. } => Some(documentation),
            _ => None,
        }
    }

    /// The invariant itself, without its documentation (a `scoped` block's members keep theirs).
    pub fn undocumented(&self) -> &Invariant {
        match self {
            Invariant::Documented { invariant, .. } => invariant.undocumented(),
            plain => plain,
        }
    }

    /// Whether this invariant, or a member of its `scoped` block, is documented.
    pub(crate) fn has_documentation(&self) -> bool {
        match self {
            Invariant::Documented { .. } => true,
            Invariant::Scoped { invariants, .. } => {
                invariants.iter().any(Invariant::has_documentation)
            }
            _ => false,
        }
    }
}

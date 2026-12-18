//! Results shared by format-specific writers that apply [`SemanticEdit`]s.
//!
//! Rules only propose edits. A writer re-checks each target against the
//! current source and applies the edits it can make safely, reporting every
//! other target as skipped.
//!
//! [`SemanticEdit`]: crate::diagnostic::SemanticEdit

use crate::model::SourceLocation;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChangeStatus {
    Applied,
    Skipped { reason: String },
}

/// The outcome for one target of one edit. An edit with several targets, such
/// as a run of measures, produces one change per target.
#[derive(Clone, Debug)]
pub struct Change {
    /// Index of the edit in the writer's input.
    pub edit: usize,
    pub location: SourceLocation,
    pub status: ChangeStatus,
}

impl Change {
    pub fn skipped(edit: usize, location: SourceLocation, reason: impl Into<String>) -> Self {
        Self {
            edit,
            location,
            status: ChangeStatus::Skipped {
                reason: reason.into(),
            },
        }
    }
}

/// A rewritten source and what happened to each edit target.
#[derive(Clone, Debug)]
pub struct Rewrite {
    pub source: Vec<u8>,
    pub changes: Vec<Change>,
}

impl Rewrite {
    pub fn applied(&self) -> usize {
        self.changes
            .iter()
            .filter(|change| change.status == ChangeStatus::Applied)
            .count()
    }
}

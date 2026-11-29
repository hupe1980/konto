//! A producer's text, carried unchanged: on a bill section or in a letter.

use serde::{Deserialize, Serialize};

/// A producer's text block. konto places it and never edits it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextBlock {
    /// The producer's id for the block.
    pub id: String,
    /// The text.
    pub text: String,
}

//! Inline suggestions for code fixes

use crate::diagnostics::position::Span;

/// Whether `flux fix` may make a suggested edit without being asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Applicability {
    /// The only edit that gives the code the meaning it was written with.
    Safe,
    /// The edit may be wrong or change what the program means. The default, so
    /// that a new suggestion is never applied by accident.
    #[default]
    Guess,
}

/// An inline suggestion that shows how to fix the code
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlineSuggestion {
    pub replacement: String,
    pub span: Span,
    pub message: Option<String>,
    pub applicability: Applicability,
}

impl InlineSuggestion {
    /// Create a suggestion with a replacement text
    pub fn new(span: Span, replacement: impl Into<String>) -> Self {
        Self {
            span,
            replacement: replacement.into(),
            message: None,
            applicability: Applicability::default(),
        }
    }

    /// Add a message explaining the suggestion
    pub fn with_message(mut self, message: impl Into<String>) -> Self {
        self.message = Some(message.into());
        self
    }

    /// Say whether the edit may be made without asking
    pub fn with_applicability(mut self, applicability: Applicability) -> Self {
        self.applicability = applicability;
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiagnosticOutputFormat {
    Text,
    Json,
    JsonCompact,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoreDumpMode {
    None,
    Readable,
    Debug,
    /// Core with its types, as the typed lint reads it.
    Lowered,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AetherDumpMode {
    None,
    Summary,
    Debug,
    /// Each function's plan, as the Lean checker in `proofs/aether` reads it.
    Plans,
}

/// How far an invocation takes a program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunGoal {
    /// Compile it and run it.
    Run,
    /// `flux build`: compile it, and link it natively, for a later run.
    Build,
    /// `flux check`: report its errors, and leave nothing behind.
    Check,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunMode {
    Program,
    Tests,
}

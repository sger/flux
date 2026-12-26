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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunMode {
    Program,
    Tests,
}

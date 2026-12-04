//! The text field of the editor. Placeholder while it moves to GPUI: see `legacy/field.rs`.

/// What a language server writes in a line, before one of its chars.
#[derive(Clone, Debug, PartialEq)]
pub struct Hint {
    /// Counted from 0.
    pub line: usize,
    /// The char of the line it is written before.
    pub column: usize,
    pub label: String,
}

/// A block that folds: the line that opens it and the last line it holds, from 0.
pub type Fold = (usize, usize);

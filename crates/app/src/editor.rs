//! The code editor. Placeholder while it moves to GPUI: see `legacy/editor.rs`.

use std::ops::Range;

use godcode_core::complete::Completion;
use godcode_core::git::Hunk;
use godcode_core::search::Match;
use godcode_core::syntax::Language;

use crate::field;
use crate::lite::{Context, Id};

/// Over this size a text is too big to be read through at every key.
pub const LARGE_BYTES: usize = 2 * 1024 * 1024;

/// A problem underlined in the text.
pub struct Squiggle {
    pub start: usize,
    pub len: usize,
    pub line: usize,
    pub error: bool,
    pub message: String,
}

/// What the editor needs to draw one file.
pub struct Config<'a> {
    pub language: &'static Language,
    pub font_size: f32,
    pub indent: &'a str,
    pub marks: &'a [Match],
    pub current_mark: Option<usize>,
    pub squiggles: &'a [Squiggle],
    pub changes: &'a [Hunk],
    pub occurrences: &'a [Match],
    pub wrap: bool,
    pub minimap: bool,
    pub sticky: bool,
    pub note: Option<&'a str>,
    pub snippets: &'a [(String, String)],
    pub others: &'a [&'a str],
    pub files: &'a [String],
    pub breakpoints: &'a [usize],
    pub conditional: &'a [usize],
    pub stopped: Option<usize>,
    pub coverage: &'a [(usize, u64)],
    pub revision: u64,
    pub hints: &'a [field::Hint],
    pub folds: Option<(u64, &'a [field::Fold])>,
    pub block_caret: bool,
    pub review: Option<&'a crate::agents::Review>,
}

/// A rectangle of text being selected.
pub struct Block;

/// Per-file view state kept between frames.
#[derive(Default)]
pub struct View {
    pub scroll_to: Option<usize>,
    pub focus: bool,
    pub complete_now: bool,
    pub scroll_to_line: Option<f32>,
    pub extra: Vec<usize>,
    pub folded: Vec<usize>,
    pub fold_at_caret: bool,
    pub accepted: Option<Completion>,
    pub block: Option<Block>,
    pub block_step: Option<(isize, isize)>,
    pub reveal: bool,
}

impl View {
    pub fn completing(&self) -> bool {
        false
    }

    pub fn offer(&mut self, _caret: usize, _items: Vec<Completion>) {}

    pub fn focused() -> Self {
        Self {
            focus: true,
            ..Self::default()
        }
    }
}

/// A code-aware edit at the selection.
#[derive(Clone, Copy)]
pub enum Op {
    Newline,
    Indent,
    Outdent,
    Comment,
    Duplicate,
    DeleteLine,
    MoveUp,
    MoveDown,
    Join,
    ToggleCase,
    InvertCase,
}

/// Put the caret / selection of the editor `id` at `range`.
pub fn set_selection(ctx: &Context, id: Id, range: &Range<usize>) {
    ctx.data_mut(|data| data.insert_temp(id, range.clone()));
}

pub fn run(_ctx: &Context, _id: Id, _text: &mut String, _config: &Config<'_>, _op: Op) -> bool {
    false
}

pub fn history(
    _ctx: &Context,
    _id: Id,
    _text: &mut String,
    _view: &mut View,
    _undo: bool,
) -> Option<Range<usize>> {
    None
}

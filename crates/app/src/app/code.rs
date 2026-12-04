//! The code: editors, split view, find bar, Markdown preview, pictures and the popups
//! of the editor.

use gpui_kit::*;

use super::GodApp;
use super::view::Cx;

impl GodApp {
    /// The editor on the left, or alone.
    pub(super) fn editor_area(&mut self, _window: &mut Window, _cx: &mut Cx) -> AnyElement {
        div().into_any_element()
    }

    /// The second editor.
    pub(super) fn split_area(&mut self, _window: &mut Window, _cx: &mut Cx) -> AnyElement {
        div().into_any_element()
    }

    /// Find and replace in the file in front.
    pub(super) fn find_bar(&mut self, _window: &mut Window, _cx: &mut Cx) -> AnyElement {
        div().into_any_element()
    }

    /// The page of the Markdown file in front.
    pub(super) fn preview_panel(&mut self, _window: &mut Window, _cx: &mut Cx) -> AnyElement {
        div().into_any_element()
    }

    /// The dialogs and windows of this part that are open, over everything else.
    pub(super) fn code_overlays(
        &mut self,
        _window: &mut Window,
        _cx: &mut Cx,
        _out: &mut Vec<AnyElement>,
    ) {
    }
}

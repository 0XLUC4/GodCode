//! The panel under the code: terminal, problems, notes, answer, debugger, tests.

use gpui_kit::*;

use super::GodApp;
use super::view::Cx;

impl GodApp {
    /// The panel and its tabs.
    pub(super) fn bottom_panel(&mut self, _window: &mut Window, _cx: &mut Cx) -> AnyElement {
        div().into_any_element()
    }

    /// The dialogs and windows of this part that are open, over everything else.
    pub(super) fn bottom_overlays(
        &mut self,
        _window: &mut Window,
        _cx: &mut Cx,
        _out: &mut Vec<AnyElement>,
    ) {
    }
}

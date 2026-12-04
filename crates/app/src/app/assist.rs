//! The assistant at the right of the window, the changes of the agents, and the page
//! shown inside the window.

use gpui_kit::*;

use super::GodApp;
use super::view::Cx;

impl GodApp {
    /// The chat.
    pub(super) fn assistant_panel(&mut self, _window: &mut Window, _cx: &mut Cx) -> AnyElement {
        div().into_any_element()
    }

    /// The page shown inside the window.
    pub(super) fn web_panel(&mut self, _window: &mut Window, _cx: &mut Cx) -> AnyElement {
        div().into_any_element()
    }

    /// The dialogs and windows of this part that are open, over everything else.
    pub(super) fn assist_overlays(
        &mut self,
        _window: &mut Window,
        _cx: &mut Cx,
        _out: &mut Vec<AnyElement>,
    ) {
    }
}

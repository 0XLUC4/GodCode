//! The windows of the tools: Docker, PostgreSQL, SQLite, merge, diff, plugins, the
//! insight and power tools, the new project wizard.

use gpui_kit::*;

use super::GodApp;
use super::view::Cx;

impl GodApp {
    /// The offer to install a missing language server.
    pub(super) fn server_offer(&mut self, _window: &mut Window, _cx: &mut Cx) -> AnyElement {
        div().into_any_element()
    }

    /// The dialogs and windows of this part that are open, over everything else.
    pub(super) fn window_overlays(
        &mut self,
        _window: &mut Window,
        _cx: &mut Cx,
        _out: &mut Vec<AnyElement>,
    ) {
    }
}

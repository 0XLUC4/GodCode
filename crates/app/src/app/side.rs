//! The views of the side bar: files, search, Git, structure.

use gpui_kit::*;

use super::GodApp;
use super::view::Cx;

impl GodApp {
    /// The files of the folder.
    pub(super) fn explorer_panel(&mut self, _window: &mut Window, _cx: &mut Cx) -> AnyElement {
        div().into_any_element()
    }

    /// Search in the files of the folder.
    pub(super) fn search_panel(&mut self, _window: &mut Window, _cx: &mut Cx) -> AnyElement {
        div().into_any_element()
    }

    /// The changes, the commit and the branches.
    pub(super) fn git_panel(&mut self, _window: &mut Window, _cx: &mut Cx) -> AnyElement {
        div().into_any_element()
    }

    /// The outline of the file in front.
    pub(super) fn structure_panel(&mut self, _window: &mut Window, _cx: &mut Cx) -> AnyElement {
        div().into_any_element()
    }

    /// The dialogs and windows of this part that are open, over everything else.
    pub(super) fn side_overlays(
        &mut self,
        _window: &mut Window,
        _cx: &mut Cx,
        _out: &mut Vec<AnyElement>,
    ) {
    }
}

//! The frame of the window: menus, tabs, status bar, activity bar, welcome screen, and the
//! dialogs that pick (quick open, prompts, lists).

use gpui_kit::*;

use super::GodApp;
use super::view::Cx;

impl GodApp {
    /// The menus, across the top.
    pub(super) fn menu_bar(&mut self, _window: &mut Window, _cx: &mut Cx) -> AnyElement {
        div().into_any_element()
    }

    /// The tabs of the open files.
    pub(super) fn editor_tabs(&mut self, _window: &mut Window, _cx: &mut Cx) -> AnyElement {
        div().into_any_element()
    }

    /// The path of the file in front and the symbol of the caret.
    pub(super) fn breadcrumbs(&mut self, _window: &mut Window, _cx: &mut Cx) -> AnyElement {
        div().into_any_element()
    }

    /// The bar at the bottom.
    pub(super) fn status_bar(&mut self, _window: &mut Window, _cx: &mut Cx) -> AnyElement {
        div().into_any_element()
    }

    /// The column of views at the left.
    pub(super) fn activity_bar(&mut self, _window: &mut Window, _cx: &mut Cx) -> AnyElement {
        div().into_any_element()
    }

    /// The home screen.
    pub(super) fn welcome(&mut self, _window: &mut Window, _cx: &mut Cx) -> AnyElement {
        div().into_any_element()
    }

    /// The dialogs and windows of this part that are open, over everything else.
    pub(super) fn chrome_overlays(
        &mut self,
        _window: &mut Window,
        _cx: &mut Cx,
        _out: &mut Vec<AnyElement>,
    ) {
    }
}

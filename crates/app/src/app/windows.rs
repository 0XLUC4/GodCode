//! The windows of the tools: Docker, PostgreSQL, SQLite, merge, diff, plugins, the
//! insight and power tools, the new project wizard.
//!
//! They float over the editor as they did under egui: each can be dragged by its title
//! and closes with its button or Escape. Those that ask a question (a new project, a
//! plugin that wants to read the project) stand alone over a dimmed window.

mod compare;
mod data;
mod plugins;

use std::collections::HashMap;

use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Sizable as _, checkbox::Checkbox};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::GodApp;
use super::view::Cx;
use crate::ui::{self, pal};

/// Where the floating windows were dragged to, the one being dragged, and what gives each
/// the keyboard.
#[derive(Default)]
pub(super) struct Floating {
    moved: HashMap<&'static str, Point<Pixels>>,
    dragging: Option<Drag>,
    focus: HashMap<&'static str, FocusHandle>,
    /// The windows drawn in this frame: the others were closed.
    seen: Vec<&'static str>,
}

struct Drag {
    key: &'static str,
    /// Where the pointer was pressed, and where the window was then.
    from: Point<Pixels>,
    start: Point<Pixels>,
}

/// What a floating window is called and how big it is.
pub(super) struct Frame {
    pub key: &'static str,
    pub glyph: Option<&'static str>,
    pub title: SharedString,
    pub width: f32,
    pub height: f32,
    /// The window keeps its height and its body fills it (lists that scroll on their
    /// own); otherwise it is as tall as what it holds, up to its height.
    pub fill: bool,
}

impl Frame {
    pub fn new(key: &'static str, title: impl Into<SharedString>, width: f32, height: f32) -> Self {
        Self {
            key,
            glyph: None,
            title: title.into(),
            width,
            height,
            fill: false,
        }
    }

    pub fn glyph(mut self, glyph: &'static str) -> Self {
        self.glyph = Some(glyph);
        self
    }

    pub fn fill(mut self) -> Self {
        self.fill = true;
        self
    }
}

impl GodApp {
    /// The offer to install a missing language server.
    pub(super) fn server_offer(&mut self, _window: &mut Window, cx: &mut Cx) -> AnyElement {
        self.server_offer_bar(cx)
    }

    /// The dialogs and windows of this part that are open, over everything else.
    pub(super) fn window_overlays(
        &mut self,
        window: &mut Window,
        cx: &mut Cx,
        out: &mut Vec<AnyElement>,
    ) {
        let shown = [
            self.diff_window(window, cx),
            self.docker_window(window, cx),
            self.secrets_window(window, cx),
            self.ports_window(window, cx),
            self.xray_window(window, cx),
            self.mock_window(window, cx),
            self.toolbox_window(window, cx),
            self.regex_window(window, cx),
            self.time_window(window, cx),
            self.postgres_window(window, cx),
            self.plugin_window(window, cx),
            self.merge_window(window, cx),
            self.database_window(window, cx),
            // Those that wait for an answer go over the others.
            self.plugin_consent(window, cx),
            self.new_project_window(window, cx),
        ];
        out.extend(shown.into_iter().flatten());
        let seen = std::mem::take(&mut self.floating.seen);
        self.floating.moved.retain(|key, _| seen.contains(key));
        self.floating.focus.retain(|key, _| seen.contains(key));
        if self.floating.dragging.is_some() {
            out.push(self.drag_layer(cx));
        }
    }

    /// A floating window around `body`; `close` closes it.
    pub(super) fn floating(
        &mut self,
        frame: Frame,
        body: impl IntoElement,
        close: fn(&mut GodApp),
        window: &mut Window,
        cx: &mut Cx,
    ) -> AnyElement {
        let p = pal();
        let key = frame.key;
        self.floating.seen.push(key);
        // A window just opened takes the keyboard, so that Escape closes it.
        let focus = match self.floating.focus.get(key) {
            Some(focus) => focus.clone(),
            None => {
                let focus = cx.focus_handle();
                focus.focus(window, cx);
                self.floating.focus.insert(key, focus.clone());
                focus
            }
        };
        let moved = self.floating.moved.get(key).copied().unwrap_or_default();
        let grab = cx.listener(move |this, event: &MouseDownEvent, _, cx| {
            let start = this.floating.moved.get(key).copied().unwrap_or_default();
            this.floating.dragging = Some(Drag {
                key,
                from: event.position,
                start,
            });
            cx.notify();
        });
        let title = div()
            .id(SharedString::from(format!("{key}-title")))
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .h(px(34.0))
            .pl_3()
            .pr_1()
            .border_b_1()
            .border_color(p.border)
            .font_weight(FontWeight::SEMIBOLD)
            .on_mouse_down(MouseButton::Left, grab)
            .when_some(frame.glyph, |title, glyph| {
                title.child(ui::icon(glyph).text_color(p.text_dim))
            })
            .child(div().flex_1().min_w_0().truncate().child(frame.title))
            .child(
                ui::icon_button(SharedString::from(format!("{key}-close")), crate::icon::X, "Close")
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        close(this);
                        cx.notify();
                    })),
            );
        let body = div()
            .id(SharedString::from(format!("{key}-body")))
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap_2()
            .p_3()
            .when(!frame.fill, |body| body.overflow_y_scroll())
            .child(body);
        let panel = div()
            .id(key)
            .track_focus(&focus)
            .relative()
            .left(moved.x)
            .top(moved.y)
            .flex()
            .flex_col()
            .w(px(frame.width))
            .max_w(relative(0.96))
            .map(|panel| match frame.fill {
                true => panel.h(px(frame.height)).max_h(relative(0.92)),
                false => panel.max_h(px(frame.height)),
            })
            .rounded(px(10.0))
            .border_1()
            .border_color(p.border)
            .bg(p.panel)
            .text_color(p.text)
            .shadow_lg()
            .overflow_hidden()
            .occlude()
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    close(this);
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .child(title)
            .child(body);
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .child(panel)
            .into_any_element()
    }

    /// Over everything while a window is dragged: it follows the pointer.
    fn drag_layer(&mut self, cx: &mut Cx) -> AnyElement {
        div()
            .id("window-drag")
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                let Some(drag) = &this.floating.dragging else {
                    return;
                };
                // Let go outside the window: the drag is over.
                if event.pressed_button != Some(MouseButton::Left) {
                    this.floating.dragging = None;
                } else {
                    let at = drag.start + (event.position - drag.from);
                    this.floating.moved.insert(drag.key, at);
                }
                cx.notify();
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    this.floating.dragging = None;
                    cx.notify();
                }),
            )
            .into_any_element()
    }
}

// ------------------------------------------------------------- pieces of the windows

/// Something is being worked on.
pub(super) fn spinner() -> impl IntoElement {
    Spinner::new().small().color(pal().text_dim)
}

/// A spinner and what is waited for.
pub(super) fn waiting(text: &'static str) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(spinner())
        .child(text)
}

/// Text in the colour of errors.
pub(super) fn error(text: impl Into<SharedString>) -> Div {
    div().text_color(pal().error).child(text.into())
}

/// Text in the code font.
pub(super) fn code(text: impl Into<SharedString>, cx: &App) -> Div {
    div().font_family(ui::code_font(cx)).child(text.into())
}

/// Text that opens something when clicked.
pub(super) fn link(id: impl Into<ElementId>, text: impl Into<SharedString>) -> Stateful<Div> {
    let p = pal();
    div()
        .id(id)
        .text_color(p.accent_text)
        .cursor_pointer()
        .hover(|style| style.underline())
        .child(text.into())
}

/// A box ticked or not.
pub(super) fn checkbox(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    checked: bool,
    toggled: impl Fn(&bool, &mut Window, &mut App) + 'static,
) -> Checkbox {
    Checkbox::new(id)
        .label(label.into())
        .checked(checked)
        .on_click(toggled)
}

/// A button that does nothing while `enabled` is false.
pub(super) fn enabled(button: Stateful<Div>, enabled: bool) -> Stateful<Div> {
    button.when(!enabled, |button| {
        button.opacity(0.45).cursor_default().hover(|style| style)
    })
}

/// A table whose columns are as wide as what they hold, one row in two shaded.
pub(super) fn grid(columns: u16, header: Option<Vec<SharedString>>, rows: Vec<Vec<AnyElement>>) -> Div {
    let p = pal();
    let mut cells: Vec<AnyElement> = Vec::new();
    if let Some(header) = header {
        cells.extend(header.into_iter().map(|name| {
            cell()
                .text_color(p.text_dim)
                .font_weight(FontWeight::SEMIBOLD)
                .child(name)
                .into_any_element()
        }));
    }
    for (index, row) in rows.into_iter().enumerate() {
        let shaded = index % 2 == 1;
        cells.extend(row.into_iter().map(|value| {
            cell()
                .when(shaded, |cell| cell.bg(ui::alpha(p.hover, 0.5)))
                .child(value)
                .into_any_element()
        }));
    }
    div().grid().grid_cols_max_content(columns).children(cells)
}

fn cell() -> Div {
    div()
        .flex()
        .items_center()
        .gap_1()
        .px_2()
        .py_0p5()
        .whitespace_nowrap()
}

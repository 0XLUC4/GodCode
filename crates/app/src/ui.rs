//! Small shared pieces of the GPUI interface: the colours of the scheme in use, icons,
//! buttons, rows of lists, dialogs, and text fields bound to a `String` of the app.

use std::borrow::Cow;
use std::collections::HashMap;

use gpui_kit::base::input::{InputBaseState, InputModeKind};
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::lite::{Color32, Id};
use crate::theme;

/// The family of the icon glyphs of [`crate::icon`], outlined and filled.
pub const ICONS: &str = "Phosphor";
pub const ICONS_FILLED: &str = "Phosphor-Fill";
/// The family of the logos of languages and tools: devicon, under the MIT licence.
pub const LOGOS: &str = "devicon";
/// The code font when the user chose none.
pub const CODE_FONT: &str = if cfg!(target_os = "macos") {
    "Menlo"
} else if cfg!(windows) {
    "Consolas"
} else {
    "DejaVu Sans Mono"
};

const PHOSPHOR: &[u8] = include_bytes!("../../../assets/Phosphor.ttf");
const PHOSPHOR_FILL: &[u8] = include_bytes!("../../../assets/Phosphor-Fill.ttf");
const DEVICON: &[u8] = include_bytes!("../../../assets/devicon.ttf");

/// Whether `bytes` are those of a font file: TrueType, OpenType or a collection of them.
pub fn is_font(bytes: &[u8]) -> bool {
    let starts: [&[u8]; 4] = [&[0, 1, 0, 0], b"OTTO", b"true", b"ttcf"];
    starts.iter().any(|start| bytes.starts_with(start))
}

/// Give the text system the fonts of the icons.
pub fn register_fonts(cx: &mut App) {
    let fonts = [PHOSPHOR, PHOSPHOR_FILL, DEVICON].map(Cow::Borrowed).to_vec();
    if let Err(err) = cx.text_system().add_fonts(fonts) {
        eprintln!("{}: the icons cannot be drawn: {err}", crate::APP_NAME);
    }
}

/// Load the font of `bytes` for the code; its family, or `None` when it is no font.
pub fn load_code_font(bytes: Vec<u8>, cx: &mut App) -> Option<SharedString> {
    let before: std::collections::HashSet<String> =
        cx.text_system().all_font_names().into_iter().collect();
    cx.text_system().add_fonts(vec![Cow::Owned(bytes)]).ok()?;
    let added = cx.text_system().all_font_names();
    added
        .into_iter()
        .find(|name| !before.contains(name))
        .map(SharedString::from)
}

/// The code font in use, as a global.
pub struct CodeFont(pub SharedString);

impl Global for CodeFont {}

pub fn code_font(cx: &App) -> SharedString {
    cx.try_global::<CodeFont>()
        .map_or_else(|| CODE_FONT.into(), |font| font.0.clone())
}

// --------------------------------------------------------------------- colours

/// The colours of the scheme in use, ready for GPUI.
#[derive(Clone, Copy)]
pub struct Pal {
    pub bg: Hsla,
    pub panel: Hsla,
    pub surface: Hsla,
    pub hover: Hsla,
    pub border: Hsla,
    pub text: Hsla,
    pub text_dim: Hsla,
    pub accent: Hsla,
    pub accent_text: Hsla,
    pub selected: Hsla,
    pub canvas: Hsla,
    pub success: Hsla,
    pub error: Hsla,
    pub dark: bool,
}

pub fn pal() -> Pal {
    let scheme = theme::current();
    let p = scheme.palette;
    Pal {
        bg: p.bg.into(),
        panel: p.panel.into(),
        surface: p.surface.into(),
        hover: p.hover.into(),
        border: p.border.into(),
        text: p.text.into(),
        text_dim: p.text_dim.into(),
        accent: p.accent.into(),
        accent_text: p.accent_text.into(),
        selected: p.selected.into(),
        canvas: p.canvas.into(),
        success: p.success.into(),
        error: p.error.into(),
        dark: scheme.dark,
    }
}

pub fn hsla(color: Color32) -> Hsla {
    color.into()
}

/// `color` with the given opacity.
pub fn alpha(color: Hsla, opacity: f32) -> Hsla {
    Hsla { a: opacity, ..color }
}

/// Make the widgets of GPUI Component take the colours of the scheme in use.
pub fn sync_theme(window: &mut Window, cx: &mut App) {
    let p = pal();
    let mode = if p.dark {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    Theme::change(mode, Some(window), cx);
    let theme = Theme::global_mut(cx);
    let colors = &mut theme.colors;
    colors.background = p.bg;
    colors.foreground = p.text;
    colors.border = p.border;
    colors.input = p.border;
    colors.ring = p.accent;
    colors.popover = p.panel;
    colors.popover_foreground = p.text;
    colors.accent = p.hover;
    colors.accent_foreground = p.text;
    colors.muted = p.surface;
    colors.muted_foreground = p.text_dim;
    colors.list = p.panel;
    colors.list_hover = p.hover;
    colors.list_active = p.selected;
    colors.list_active_border = p.accent;
    colors.secondary = p.surface;
    colors.secondary_foreground = p.text;
    colors.secondary_hover = p.hover;
    colors.secondary_active = p.selected;
    colors.primary = p.accent;
    colors.primary_foreground = p.bg;
    colors.caret = p.text;
    colors.selection = alpha(p.accent, 0.3);
    colors.scrollbar = transparent_black();
    colors.link = p.accent_text;
    theme.radius = px(6.0);
    theme.radius_lg = px(10.0);
    window.refresh();
}

// ----------------------------------------------------------------------- icons

/// A glyph of [`crate::icon`], at the size of the text around it.
pub fn icon(glyph: &'static str) -> Div {
    div()
        .flex_none()
        .font_family(ICONS)
        .child(SharedString::new_static(glyph))
}

/// A filled glyph of [`crate::icon`].
pub fn icon_filled(glyph: &'static str) -> Div {
    div()
        .flex_none()
        .font_family(ICONS_FILLED)
        .child(SharedString::new_static(glyph))
}

/// An icon and a label side by side.
pub fn with_icon(glyph: &'static str, label: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .items_center()
        .gap_1p5()
        .child(icon(glyph))
        .child(label.into())
}

// --------------------------------------------------------------------- buttons

/// A square button showing a glyph, with a tooltip.
pub fn icon_button(id: impl Into<ElementId>, glyph: &'static str, tip: &'static str) -> Stateful<Div> {
    let p = pal();
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(28.0))
        .rounded(px(6.0))
        .text_color(p.text_dim)
        .cursor_pointer()
        .hover(move |style| style.bg(p.hover).text_color(p.text))
        .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(tip).build(window, cx))
        .child(icon(glyph))
}

/// A smaller [`icon_button`], for the close button of a tab and the like.
pub fn small_icon_button(id: impl Into<ElementId>, glyph: &'static str, tip: &'static str) -> Stateful<Div> {
    icon_button(id, glyph, tip).size(px(20.0)).text_sm()
}

/// An [`icon_button`] that shows whether what it switches is on.
pub fn toggle_button(
    id: impl Into<ElementId>,
    glyph: &'static str,
    tip: &'static str,
    on: bool,
) -> Stateful<Div> {
    let p = pal();
    icon_button(id, glyph, tip).when(on, |button| button.bg(p.selected).text_color(p.text))
}

/// A button with a label, framed.
pub fn button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    button_frame(id).child(label.into())
}

/// A [`button`] with a glyph before its label.
pub fn icon_text_button(
    id: impl Into<ElementId>,
    glyph: &'static str,
    label: impl Into<SharedString>,
) -> Stateful<Div> {
    button_frame(id).child(icon(glyph)).child(label.into())
}

fn button_frame(id: impl Into<ElementId>) -> Stateful<Div> {
    let p = pal();
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .gap_1p5()
        .h(px(26.0))
        .px_2p5()
        .rounded(px(6.0))
        .border_1()
        .border_color(p.border)
        .bg(p.surface)
        .text_color(p.text)
        .text_sm()
        .cursor_pointer()
        .hover(move |style| style.bg(p.hover))
}

/// The main button of a dialog: filled with the accent.
pub fn primary_button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    let p = pal();
    button(id, label)
        .bg(p.accent)
        .border_color(p.accent)
        .text_color(p.bg)
        .hover(move |style| style.bg(alpha(p.accent, 0.85)))
}

/// A row of a list: full width, highlighted under the pointer or when chosen.
pub fn list_row(id: impl Into<ElementId>, chosen: bool) -> Stateful<Div> {
    let p = pal();
    div()
        .id(id)
        .flex()
        .items_center()
        .gap_1p5()
        .w_full()
        .h(px(22.0))
        .px_2()
        .flex_none()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_color(p.text)
        .cursor_pointer()
        .when(chosen, |row| row.bg(p.selected))
        .hover(move |style| style.bg(if chosen { p.selected } else { p.hover }))
}

/// A thin line between parts.
pub fn separator() -> Div {
    div().h(px(1.0)).w_full().flex_none().bg(pal().border)
}

/// A title of a part of a panel or dialog.
pub fn heading(text: impl Into<SharedString>) -> Div {
    div()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(pal().text_dim)
        .child(text.into())
}

/// Text that matters less.
pub fn dim(text: impl Into<SharedString>) -> Div {
    div().text_color(pal().text_dim).child(text.into())
}

/// A dialog in the middle of the window, over a dimmed backdrop. A click on the backdrop
/// calls `dismiss`.
pub fn dialog(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    width: f32,
    dismiss: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let p = pal();
    let title: SharedString = title.into();
    div()
        .id(id)
        .flex()
        .flex_col()
        .w(px(width))
        .max_h(relative(0.85))
        .p_4()
        .gap_3()
        .rounded(px(12.0))
        .border_1()
        .border_color(p.border)
        .bg(p.panel)
        .text_color(p.text)
        .shadow_lg()
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .when(!title.is_empty(), |dialog| {
            dialog.child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
        })
        .with_dismiss(dismiss)
}

trait WithDismiss {
    fn with_dismiss(self, dismiss: impl Fn(&mut Window, &mut App) + 'static) -> Self;
}

impl WithDismiss for Stateful<Div> {
    fn with_dismiss(self, dismiss: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        let dismiss = std::rc::Rc::new(dismiss);
        self.on_key_down(move |event, window, cx| {
            if event.keystroke.key == "escape" {
                dismiss(window, cx);
                cx.stop_propagation();
            }
        })
    }
}

/// The backdrop a [`dialog`] stands on, the whole window; `on_click` on it dismisses.
pub fn backdrop(content: impl IntoElement, dismiss: impl Fn(&mut Window, &mut App) + 'static) -> Div {
    div()
        .absolute()
        .inset_0()
        .flex()
        .items_start()
        .justify_center()
        .pt(px(72.0))
        .bg(black().opacity(0.35))
        .on_mouse_down(MouseButton::Left, move |_, window, cx| dismiss(window, cx))
        .child(content)
}

// ----------------------------------------------------------------- text fields

/// What happened in a text field since it was last asked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FieldNews {
    /// Enter was pressed in it.
    pub entered: bool,
    /// It gained the keyboard, or lost it.
    pub focused: bool,
    pub blurred: bool,
}

/// The state of a field: one line, or several.
enum Bound {
    Line(Entity<InputState>),
    Area(Entity<TextareaState>),
}

impl Bound {
    fn value(&self, cx: &App) -> String {
        match self {
            Bound::Line(state) => state.read(cx).value().to_string(),
            Bound::Area(state) => state.read(cx).value().to_string(),
        }
    }

    fn set_value<V>(&self, text: String, window: &mut Window, cx: &mut Context<V>) {
        match self {
            Bound::Line(state) => state.update(cx, |state, cx| state.set_value(text, window, cx)),
            Bound::Area(state) => state.update(cx, |state, cx| state.set_value(text, window, cx)),
        }
    }

    fn focus<V>(&self, window: &mut Window, cx: &mut Context<V>) {
        match self {
            Bound::Line(state) => state.update(cx, |state, cx| state.focus(window, cx)),
            Bound::Area(state) => state.update(cx, |state, cx| state.focus(window, cx)),
        }
    }

    fn is_focused(&self, window: &Window, cx: &App) -> bool {
        match self {
            Bound::Line(state) => state.read(cx).focus_handle(cx).is_focused(window),
            Bound::Area(state) => state.read(cx).focus_handle(cx).is_focused(window),
        }
    }
}

/// Tell the field `id` of the view what happens in `state`.
fn watch<V: 'static, M: InputModeKind>(
    state: &Entity<InputBaseState<M>>,
    id: Id,
    window: &mut Window,
    cx: &mut Context<V>,
    fields_of: fn(&mut V) -> &mut Fields,
) -> Subscription {
    cx.subscribe_in(state, window, move |view, _, event, _, cx| {
        let Some(field) = fields_of(view).fields.get_mut(&id) else {
            return;
        };
        match event {
            InputEvent::PressEnter { .. } => field.news.entered = true,
            InputEvent::Focus => field.news.focused = true,
            InputEvent::Blur => field.news.blurred = true,
            InputEvent::Change => {}
        }
        cx.notify();
    })
}

struct Field {
    state: Bound,
    /// The text as it was last made the same on both sides.
    synced: String,
    news: FieldNews,
    _events: Subscription,
}

/// The text fields of a view, by id, each bound to a `String` the view owns: what is typed
/// goes to the string, and what the view writes in the string shows in the field.
#[derive(Default)]
pub struct Fields {
    fields: HashMap<Id, Field>,
    /// Ids of the fields drawn in this frame: the others are dropped at its end.
    seen: Vec<Id>,
}

impl Fields {
    /// The state of the field `id`, bound to `value`. `make` sets the field up the first
    /// time (a placeholder, several lines…).
    pub fn bind<V: 'static>(
        &mut self,
        id: Id,
        value: &mut String,
        window: &mut Window,
        cx: &mut Context<V>,
        make: impl FnOnce(InputState) -> InputState,
        fields_of: fn(&mut V) -> &mut Fields,
    ) -> Entity<InputState> {
        let make = |window: &mut Window, cx: &mut Context<V>| {
            let state = cx.new(|cx| make(InputState::new(window, cx)));
            let events = watch(&state, id, window, cx, fields_of);
            (Bound::Line(state), events)
        };
        match self.bind_state(id, value, window, cx, make, |bound| matches!(bound, Bound::Line(_))) {
            Bound::Line(state) => state.clone(),
            Bound::Area(_) => unreachable!("a field of one line was asked"),
        }
    }

    /// As [`Fields::bind`], for a field of several lines.
    pub fn bind_area<V: 'static>(
        &mut self,
        id: Id,
        value: &mut String,
        window: &mut Window,
        cx: &mut Context<V>,
        make: impl FnOnce(TextareaState) -> TextareaState,
        fields_of: fn(&mut V) -> &mut Fields,
    ) -> Entity<TextareaState> {
        let make = |window: &mut Window, cx: &mut Context<V>| {
            let state = cx.new(|cx| make(TextareaState::new(window, cx)));
            let events = watch(&state, id, window, cx, fields_of);
            (Bound::Area(state), events)
        };
        match self.bind_state(id, value, window, cx, make, |bound| matches!(bound, Bound::Area(_))) {
            Bound::Area(state) => state.clone(),
            Bound::Line(_) => unreachable!("a field of several lines was asked"),
        }
    }

    /// The field `id`, made by `make` the first time (or when it was of the other kind),
    /// and its text made the same as `value`.
    fn bind_state<V: 'static>(
        &mut self,
        id: Id,
        value: &mut String,
        window: &mut Window,
        cx: &mut Context<V>,
        make: impl FnOnce(&mut Window, &mut Context<V>) -> (Bound, Subscription),
        is_kind: fn(&Bound) -> bool,
    ) -> &Bound {
        self.seen.push(id);
        if self.fields.get(&id).is_some_and(|field| !is_kind(&field.state)) {
            self.fields.remove(&id);
        }
        let field = self.fields.entry(id).or_insert_with(|| {
            let (state, events) = make(window, cx);
            state.set_value(value.clone(), window, cx);
            Field {
                state,
                synced: value.clone(),
                news: FieldNews::default(),
                _events: events,
            }
        });
        let typed = field.state.value(cx);
        if typed != field.synced {
            // Typed by the user since: the view takes it.
            value.clone_from(&typed);
            field.synced = typed;
        } else if *value != field.synced {
            // Written by the view: the field shows it.
            let written = value.clone();
            field.state.set_value(written.clone(), window, cx);
            field.synced = written;
        }
        &field.state
    }

    /// What happened in the field `id` since the last call.
    pub fn news(&mut self, id: Id) -> FieldNews {
        self.fields
            .get_mut(&id)
            .map(|field| std::mem::take(&mut field.news))
            .unwrap_or_default()
    }

    /// Give the keyboard to the field `id`.
    pub fn focus<V>(&self, id: Id, window: &mut Window, cx: &mut Context<V>) {
        if let Some(field) = self.fields.get(&id) {
            field.state.focus(window, cx);
        }
    }

    /// Whether the field `id` has the keyboard.
    pub fn is_focused(&self, id: Id, window: &Window, cx: &App) -> bool {
        self.fields
            .get(&id)
            .is_some_and(|field| field.state.is_focused(window, cx))
    }

    /// Drop the fields not drawn since the last call: their dialog is closed.
    pub fn end_frame(&mut self) {
        let seen = std::mem::take(&mut self.seen);
        self.fields.retain(|id, _| seen.contains(id));
    }
}

/// A single-line field for `state`.
pub fn input(state: &Entity<InputState>) -> Input {
    Input::new(state)
}

/// A field of several lines for `state`.
pub fn textarea(state: &Entity<TextareaState>) -> Textarea {
    Textarea::new(state)
}

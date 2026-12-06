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
    cx.set_global(SyncedScheme(theme::current()));
    window.refresh();
}

/// The scheme the widgets of GPUI Component were last given.
struct SyncedScheme(&'static theme::Scheme);

impl Global for SyncedScheme {}

/// [`sync_theme`], when the scheme in use changed since it last ran.
pub fn sync_theme_if_changed(window: &mut Window, cx: &mut App) {
    let synced = cx.try_global::<SyncedScheme>();
    if synced.is_none_or(|synced| !std::ptr::eq(synced.0, theme::current())) {
        sync_theme(window, cx);
    }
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

/// The icon of a file as [`crate::tools::file_icon`] tells it: the logo of its language,
/// its initials on a square of its colour, or a glyph.
pub fn file_icon(file: &crate::tools::FileIcon) -> Div {
    let color = hsla(file.color);
    let slot = div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .w(px(18.0));
    if let Some(logo) = file.logo {
        return slot
            .font_family(LOGOS)
            .text_size(px(15.0))
            .text_color(color)
            .child(SharedString::from(logo.to_string()));
    }
    let Some(label) = file.badge else {
        return slot.child(
            icon_filled(file.glyph)
                .text_size(px(16.0))
                .text_color(color),
        );
    };
    // Dark ink on a light colour, white on a dark one.
    let [red, green, blue, _] = file.color.to_array();
    let light = u32::from(red) * 299 + u32::from(green) * 587 + u32::from(blue) * 114 > 150_000;
    let ink: Hsla = if light { rgb(0x14161A).into() } else { white() };
    slot.child(
        div()
            .flex()
            .items_center()
            .justify_center()
            .w(px(17.0))
            .h(px(15.0))
            .rounded(px(3.0))
            .bg(color)
            .font_family(CODE_FONT)
            .text_size(px(if label.len() > 1 { 9.0 } else { 10.5 }))
            .text_color(ink)
            .child(label),
    )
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
        .size(px(26.0))
        .rounded(px(6.0))
        .text_size(px(16.0))
        .text_color(p.text_dim)
        .cursor_pointer()
        .hover(move |style| style.bg(p.hover).text_color(p.text))
        .active(move |style| style.bg(p.selected).text_color(p.text))
        .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(tip).build(window, cx))
        .child(icon(glyph))
}

/// A smaller [`icon_button`], for the close button of a tab and the like.
pub fn small_icon_button(id: impl Into<ElementId>, glyph: &'static str, tip: &'static str) -> Stateful<Div> {
    icon_button(id, glyph, tip).size(px(20.0)).rounded(px(4.0)).text_size(px(13.0))
}

/// The close button of a tab: it stands out from the tab under the pointer, which has
/// the hover colour of a plain button already.
pub fn close_button(id: impl Into<ElementId>, glyph: &'static str, tip: &'static str) -> Stateful<Div> {
    let p = pal();
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(18.0))
        .rounded(px(4.0))
        .text_size(px(12.0))
        .text_color(p.text_dim)
        .cursor_pointer()
        .hover(move |style| style.bg(alpha(p.text, 0.14)).text_color(p.text))
        .active(move |style| style.bg(alpha(p.text, 0.22)))
        .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(tip).build(window, cx))
        .child(icon(glyph))
}

/// An [`icon_button`] that shows whether what it switches is on.
pub fn toggle_button(
    id: impl Into<ElementId>,
    glyph: &'static str,
    tip: &'static str,
    on: bool,
) -> Stateful<Div> {
    let p = pal();
    icon_button(id, glyph, tip).when(on, |button| button.bg(p.selected).text_color(p.accent_text))
}

/// A button with a label, framed.
pub fn button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    let p = pal();
    framed(id, p.surface, p.border, p.text, p.hover).child(label.into())
}

/// A [`button`] with a glyph before its label.
pub fn icon_text_button(
    id: impl Into<ElementId>,
    glyph: &'static str,
    label: impl Into<SharedString>,
) -> Stateful<Div> {
    let p = pal();
    framed(id, p.surface, p.border, p.text, p.hover)
        .child(icon(glyph))
        .child(label.into())
}

/// The main button of a dialog: filled with the accent.
pub fn primary_button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    let p = pal();
    framed(id, p.accent, p.accent, gpui_kit::white(), alpha(p.accent, 0.85)).child(label.into())
}

/// A framed button in these colours. GPUI takes one hover style per element: it is set
/// here, once.
fn framed(id: impl Into<ElementId>, fill: Hsla, border: Hsla, text: Hsla, hover: Hsla) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .gap_1p5()
        .h(px(28.0))
        .px(px(14.0))
        .rounded(px(6.0))
        .border_1()
        .border_color(border)
        .bg(fill)
        .shadow_xs()
        .text_color(text)
        .text_size(px(13.0))
        .cursor_pointer()
        .hover(move |style| style.bg(hover))
        .active(|style| style.opacity(0.8))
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
        .h(px(24.0))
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

struct Field<S: 'static = InputState> {
    state: Entity<S>,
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
    /// The fields of several lines.
    areas: HashMap<Id, Field<TextareaState>>,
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
        self.seen.push(id);
        let field = self.fields.entry(id).or_insert_with(|| {
            let state = cx.new(|cx| make(InputState::new(window, cx)));
            state.update(cx, |state, cx| state.set_value(value.clone(), window, cx));
            let events = cx.subscribe_in(&state, window, move |view, _, event, _, cx| {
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
            });
            Field {
                state,
                synced: value.clone(),
                news: FieldNews::default(),
                _events: events,
            }
        });
        sync(field, value, window, cx);
        field.state.clone()
    }

    /// [`Self::bind`] for a field of several lines. Enter counts as entered, Shift+Enter
    /// starts a new line.
    pub fn bind_area<V: 'static>(
        &mut self,
        id: Id,
        value: &mut String,
        window: &mut Window,
        cx: &mut Context<V>,
        make: impl FnOnce(TextareaState) -> TextareaState,
        fields_of: fn(&mut V) -> &mut Fields,
    ) -> Entity<TextareaState> {
        self.seen.push(id);
        let field = self.areas.entry(id).or_insert_with(|| {
            let made = |cx: &mut Context<TextareaState>| {
                make(TextareaState::new(window, cx)).submit_on_enter(true)
            };
            let state = cx.new(made);
            state.update(cx, |state, cx| state.set_value(value.clone(), window, cx));
            let events = cx.subscribe_in(&state, window, move |view, _, event, _, cx| {
                let Some(field) = fields_of(view).areas.get_mut(&id) else {
                    return;
                };
                match event {
                    InputEvent::PressEnter { shift: false, .. } => field.news.entered = true,
                    InputEvent::Focus => field.news.focused = true,
                    InputEvent::Blur => field.news.blurred = true,
                    InputEvent::PressEnter { .. } | InputEvent::Change => {}
                }
                cx.notify();
            });
            Field {
                state,
                synced: value.clone(),
                news: FieldNews::default(),
                _events: events,
            }
        });
        sync(field, value, window, cx);
        field.state.clone()
    }

    /// What happened in the field `id` since the last call.
    pub fn news(&mut self, id: Id) -> FieldNews {
        let news = match self.fields.get_mut(&id) {
            Some(field) => &mut field.news,
            None => match self.areas.get_mut(&id) {
                Some(area) => &mut area.news,
                None => return FieldNews::default(),
            },
        };
        std::mem::take(news)
    }

    /// Give the keyboard to the field `id`.
    pub fn focus<V>(&self, id: Id, window: &mut Window, cx: &mut Context<V>) {
        if let Some(field) = self.fields.get(&id) {
            field.state.update(cx, |state, cx| state.focus(window, cx));
        } else if let Some(area) = self.areas.get(&id) {
            area.state.update(cx, |state, cx| state.focus(window, cx));
        }
    }

    /// Write `value` in the field `id` at once, the caret after it.
    pub fn write<V>(&mut self, id: Id, value: &str, window: &mut Window, cx: &mut Context<V>) {
        if let Some(field) = self.fields.get_mut(&id) {
            let text = value.to_owned();
            field
                .state
                .update(cx, |state, cx| state.replace_all(text, window, cx));
            field.synced = value.to_owned();
        }
    }

    /// Whether the field `id` has the keyboard.
    pub fn is_focused(&self, id: Id, window: &Window, cx: &App) -> bool {
        let handle = match self.fields.get(&id) {
            Some(field) => field.state.read(cx).focus_handle(cx),
            None => match self.areas.get(&id) {
                Some(area) => area.state.read(cx).focus_handle(cx),
                None => return false,
            },
        };
        handle.is_focused(window)
    }

    /// Drop the fields not drawn since the last call: their dialog is closed.
    pub fn end_frame(&mut self) {
        let seen = std::mem::take(&mut self.seen);
        self.fields.retain(|id, _| seen.contains(id));
        self.areas.retain(|id, _| seen.contains(id));
    }
}

/// Make `field` and `value` the same again, whichever side changed since.
fn sync<M: InputModeKind>(
    field: &mut Field<InputBaseState<M>>,
    value: &mut String,
    window: &mut Window,
    cx: &mut App,
) {
    let typed = field.state.read(cx).value().to_string();
    if typed != field.synced {
        // Typed by the user since: the view takes it.
        value.clone_from(&typed);
        field.synced = typed;
    } else if *value != field.synced {
        // Written by the view: the field shows it.
        let written = value.clone();
        field
            .state
            .update(cx, |state, cx| state.set_value(written.clone(), window, cx));
        field.synced = written;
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

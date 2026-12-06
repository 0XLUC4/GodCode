//! The editor in the window: it measures text with the text system of the window, draws
//! what [`super::show`] said, and puts what the window tells it where `show` reads it: the
//! keys in the context, the pointer and the input method in the inbox of the view.

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::{Inbox, Layer, List, Output, Tip, Touch, View};
use crate::field::{self, Family, Shape};
use crate::lite::{self, Event, Key, Modifiers};
use crate::ui::{self, hsla, pal};

/// Text measured by the text system of the window, in the font of the code.
pub struct Measure {
    text: Rc<WindowTextSystem>,
    code: Font,
    icons: Font,
    digit: f32,
    row: f32,
}

impl Measure {
    /// What measures the code at `font_size`.
    pub fn new(window: &Window, cx: &App, font_size: f32) -> Self {
        let text = Rc::clone(window.text_system());
        let code = font(ui::code_font(cx));
        let run = TextRun {
            len: 1,
            font: code.clone(),
            color: Hsla::default(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let zero = text.shape_line("0".into(), px(font_size), &[run], None);
        Self {
            text,
            code,
            icons: font(ui::ICONS_FILLED),
            digit: f32::from(zero.width()),
            row: (font_size * 1.35).round(),
        }
    }
}

impl field::Measure for Measure {
    fn digit(&self) -> f32 {
        self.digit
    }

    fn row_height(&self) -> f32 {
        self.row
    }

    fn shape(
        &mut self,
        text: &str,
        runs: &[field::Run],
        size: f32,
        family: Family,
    ) -> (Vec<f32>, Option<ShapedLine>) {
        let font = match family {
            Family::Code => &self.code,
            Family::Icons => &self.icons,
        };
        let runs: Vec<TextRun> = runs
            .iter()
            .map(|run| TextRun {
                len: run.len,
                font: font.clone(),
                color: hsla(run.color),
                background_color: run.background.map(hsla),
                underline: None,
                strikethrough: None,
            })
            .collect();
        let line = self
            .text
            .shape_line(text.to_owned().into(), px(size), &runs, None);
        // Where each char starts, from the glyphs; a char drawn by the glyph of another
        // (a ligature) starts where the one after it does.
        let starts: Vec<usize> = text.char_indices().map(|(byte, _)| byte).collect();
        let mut xs = vec![f32::NAN; starts.len() + 1];
        for glyph in line.runs.iter().flat_map(|run| &run.glyphs) {
            if let Ok(at) = starts.binary_search(&glyph.index) {
                xs[at] = f32::from(glyph.position.x);
            }
        }
        xs[starts.len()] = f32::from(line.width());
        for at in (0..starts.len()).rev() {
            if xs[at].is_nan() {
                xs[at] = xs[at + 1];
            }
        }
        (xs, Some(line))
    }
}

fn bounds_of(rect: lite::Rect) -> Bounds<Pixels> {
    Bounds::from_corners(
        point(px(rect.min.x), px(rect.min.y)),
        point(px(rect.max.x), px(rect.max.y)),
    )
}

fn pos_of(at: Point<Pixels>) -> lite::Pos2 {
    lite::pos2(f32::from(at.x), f32::from(at.y))
}

fn paint_shape(shape: &Shape, window: &mut Window, cx: &mut App) {
    match shape {
        Shape::Fill {
            rect,
            radius,
            color,
        } => window.paint_quad(fill(bounds_of(*rect), hsla(*color)).corner_radii(px(*radius))),
        Shape::Outline {
            rect,
            radius,
            width,
            color,
        } => window.paint_quad(quad(
            bounds_of(*rect),
            px(*radius),
            transparent_black(),
            px(*width),
            hsla(*color),
            BorderStyle::default(),
        )),
        Shape::Path {
            points,
            width,
            color,
        } => {
            let mut path = PathBuilder::stroke(px(*width));
            for (index, at) in points.iter().enumerate() {
                let at = point(px(at.x), px(at.y));
                if index == 0 {
                    path.move_to(at);
                } else {
                    path.line_to(at);
                }
            }
            if let Ok(path) = path.build() {
                window.paint_path(path, hsla(*color));
            }
        }
        Shape::Circle {
            center,
            radius,
            color,
        } => {
            let rect = lite::Rect::from_min_max(
                *center - lite::Vec2::splat(*radius),
                *center + lite::Vec2::splat(*radius),
            );
            window.paint_quad(fill(bounds_of(rect), hsla(*color)).corner_radii(px(*radius)));
        }
        Shape::Text { at, height, laid } => {
            for (from, to, color) in &laid.pills {
                let inset = (height * 0.12).round();
                let pill = lite::Rect::from_min_max(
                    lite::pos2(at.x + from, at.y + inset),
                    lite::pos2(at.x + to, at.y + height - inset),
                );
                window.paint_quad(fill(bounds_of(pill), hsla(*color)).corner_radii(px(4.0)));
            }
            for (x, line) in &laid.pieces {
                let origin = point(px(at.x + x), px(at.y));
                let height = px(*height);
                // A line that cannot be drawn is left out, as the text would be cut.
                let _ = line.paint_background(origin, height, TextAlign::Left, None, window, cx);
                let _ = line.paint(origin, height, TextAlign::Left, None, window, cx);
            }
        }
    }
}

fn paint_layers(layers: &[Layer], window: &mut Window, cx: &mut App) {
    for layer in layers {
        let mask = ContentMask {
            bounds: bounds_of(layer.clip),
        };
        window.with_content_mask(Some(mask), |window| {
            for shape in &layer.shapes {
                paint_shape(shape, window, cx);
            }
        });
    }
}

/// What the input method of the system says, put in the context and the inbox.
struct Typing {
    ctx: lite::Context,
    inbox: Rc<RefCell<Inbox>>,
    app: EntityId,
    /// Where the caret is, in the window.
    caret: Option<lite::Rect>,
}

impl InputHandler for Typing {
    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: 0..0,
            reversed: false,
        })
    }

    fn marked_text_range(&mut self, _window: &mut Window, _cx: &mut App) -> Option<Range<usize>> {
        self.inbox.borrow().composing.then_some(0..0)
    }

    fn text_for_range(
        &mut self,
        _range: Range<usize>,
        _adjusted: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<String> {
        None
    }

    fn replace_text_in_range(
        &mut self,
        _range: Option<Range<usize>>,
        text: &str,
        _window: &mut Window,
        cx: &mut App,
    ) {
        // What was being composed is written: it takes the place of what showed.
        let mut inbox = self.inbox.borrow_mut();
        inbox.composing = false;
        inbox.ime = None;
        drop(inbox);
        if !text.is_empty() {
            self.ctx.push_event(Event::Text(text.to_owned()));
        }
        cx.notify(self.app);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _range: Option<Range<usize>>,
        text: &str,
        _selected: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut App,
    ) {
        let mut inbox = self.inbox.borrow_mut();
        inbox.composing = true;
        inbox.ime = Some(field::Ime::Preedit(text.to_owned()));
        drop(inbox);
        cx.notify(self.app);
    }

    fn unmark_text(&mut self, _window: &mut Window, cx: &mut App) {
        let mut inbox = self.inbox.borrow_mut();
        if std::mem::take(&mut inbox.composing) {
            inbox.ime = Some(field::Ime::End);
        }
        drop(inbox);
        cx.notify(self.app);
    }

    fn bounds_for_range(
        &mut self,
        _range: Range<usize>,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<Bounds<Pixels>> {
        self.caret.map(bounds_of)
    }

    fn character_index_for_point(
        &mut self,
        _point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<usize> {
        None
    }
}

impl View {
    /// Before the editor `id` shows: it has the keyboard as far as the logic goes when
    /// the window gave it the keyboard.
    pub fn take_focus(&mut self, ctx: &lite::Context, id: lite::Id, window: &Window, cx: &mut App) {
        let handle = self.handle.get_or_insert_with(|| cx.focus_handle());
        if handle.is_focused(window) {
            ctx.set_focused(Some(id));
        } else {
            ctx.memory_mut(|memory| memory.surrender_focus(id));
        }
    }

    /// After it showed: the window gives it the keyboard, or takes it away, as the logic
    /// now has it.
    pub fn give_focus(&self, ctx: &lite::Context, id: lite::Id, window: &mut Window, cx: &mut App) {
        let Some(handle) = &self.handle else {
            return;
        };
        match (ctx.memory(|memory| memory.has_focus(id)), handle.is_focused(window)) {
            (true, false) => window.focus(handle, cx),
            (false, true) => window.blur(cx),
            _ => {}
        }
    }

    /// Where the editor was laid out the last time.
    pub fn bounds(&self) -> Option<lite::Rect> {
        self.inbox.borrow().bounds
    }
}

/// The element of an editor: it draws `output` and hears the window for `view`, waking
/// the view `app` when it heard something. `row_height`: how far a line of the wheel goes.
pub fn element(
    name: impl Into<ElementId>,
    view: &View,
    output: &mut Output,
    ctx: &lite::Context,
    app: EntityId,
    row_height: f32,
) -> Stateful<Div> {
    let inbox = Rc::clone(&view.inbox);
    let picture = std::mem::take(&mut output.picture);
    let (body, hands, caret) = (output.body, std::mem::take(&mut output.hands), output.caret_rect);
    let handle = view.handle.clone();

    let prepaint = {
        let inbox = Rc::clone(&inbox);
        move |bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
            // Laid out elsewhere than it was shown for: shown again there.
            let rect = lite::Rect::from(bounds);
            let before = inbox.borrow().bounds;
            if before != Some(rect) {
                inbox.borrow_mut().bounds = Some(rect);
                cx.notify(app);
            }
            // Never placed before: the picture was made for a made-up place.
            let moved = before.is_none();
            let whole = window.insert_hitbox(bounds, HitboxBehavior::Normal);
            let body = window.insert_hitbox(bounds_of(body), HitboxBehavior::Normal);
            let hands: Vec<Hitbox> = hands
                .iter()
                .map(|rect| window.insert_hitbox(bounds_of(*rect), HitboxBehavior::Normal))
                .collect();
            (whole, body, hands, moved)
        }
    };
    let paint = {
        let (ctx, handle) = (ctx.clone(), handle.clone());
        move |_: Bounds<Pixels>,
              (whole, body, hands, moved): (Hitbox, Hitbox, Vec<Hitbox>, bool),
              window: &mut Window,
              cx: &mut App| {
            // Drawn for a pane never laid out yet: it would flash in the corner of the
            // window. A pane that only resized keeps its last picture until the next
            // frame, instead of a blank one.
            if !moved {
                paint_layers(&picture, window, cx);
            }
            window.set_cursor_style(CursorStyle::IBeam, &body);
            for hand in &hands {
                window.set_cursor_style(CursorStyle::PointingHand, hand);
            }
            if let Some(handle) = &handle {
                let typing = Typing {
                    ctx,
                    inbox: Rc::clone(&inbox),
                    app,
                    caret,
                };
                window.handle_input(handle, typing, cx);
            }
            listen(&inbox, &whole, handle, app, row_height, window);
        }
    };

    let keys = ctx.clone();
    let mut element = div()
        .id(name)
        .relative()
        .size_full()
        .on_key_down(move |event: &KeyDownEvent, _, cx| {
            let keystroke = &event.keystroke;
            let Some(key) = Key::from_gpui(&keystroke.key) else {
                return;
            };
            let modifiers = Modifiers::from_gpui(&keystroke.modifiers);
            let clipboard = modifiers.command && !modifiers.alt && !modifiers.shift;
            let heard = match key {
                Key::C if clipboard => Event::Copy,
                Key::X if clipboard => Event::Cut,
                Key::V if clipboard => {
                    let item = cx.read_from_clipboard();
                    Event::Paste(item.and_then(|item| item.text()).unwrap_or_default())
                }
                _ => Event::Key {
                    key,
                    pressed: true,
                    repeat: event.is_held,
                    modifiers,
                },
            };
            keys.push_event(heard);
            cx.notify(app);
            // A key that types is let through: the window then says what it typed.
            let held = &keystroke.modifiers;
            let plain = !held.control && !held.platform;
            let types = keystroke.key_char.is_some() && (plain || event.prefer_character_input);
            if !types || clipboard {
                cx.stop_propagation();
            }
        })
        .child(canvas(prepaint, paint).size_full());
    if let Some(handle) = &handle {
        element = element.track_focus(handle);
    }
    // Cut, copy and paste asked from a menu.
    let heard = |ctx: &lite::Context| {
        let ctx = ctx.clone();
        move |event: Event, cx: &mut App| {
            ctx.push_event(event);
            cx.notify(app);
        }
    };
    let (copied, cut, pasted) = (heard(ctx), heard(ctx), heard(ctx));
    element
        .on_action(move |_: &component::input::Copy, _, cx| copied(Event::Copy, cx))
        .on_action(move |_: &component::input::Cut, _, cx| cut(Event::Cut, cx))
        .on_action(move |_: &component::input::Paste, _, cx| {
            let item = cx.read_from_clipboard();
            let text = item.and_then(|item| item.text()).unwrap_or_default();
            pasted(Event::Paste(text), cx);
        })
}

/// Put what the pointer does over the editor, and with its button held from there, in
/// `inbox`; and wake the view `app` for it.
fn listen(
    inbox: &Rc<RefCell<Inbox>>,
    whole: &Hitbox,
    handle: Option<FocusHandle>,
    app: EntityId,
    row_height: f32,
    window: &mut Window,
) {
    let (heard, over) = (Rc::clone(inbox), whole.clone());
    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
        if phase != DispatchPhase::Bubble || !over.is_hovered(window) {
            return;
        }
        let secondary = match event.button {
            MouseButton::Left => false,
            MouseButton::Right => true,
            _ => return,
        };
        let mut inbox = heard.borrow_mut();
        inbox.touches.push(Touch::Down {
            at: pos_of(event.position),
            secondary,
            clicks: u32::try_from(event.click_count).unwrap_or(u32::MAX),
            modifiers: Modifiers::from_gpui(&event.modifiers),
        });
        inbox.down |= !secondary;
        drop(inbox);
        if let Some(handle) = &handle {
            window.focus(handle, cx);
        }
        cx.notify(app);
    });
    let (heard, over) = (Rc::clone(inbox), whole.clone());
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
        if phase != DispatchPhase::Bubble {
            return;
        }
        let at = pos_of(event.position);
        let hover = over.is_hovered(window).then_some(at);
        let mut inbox = heard.borrow_mut();
        let mut moved = inbox.hover != hover;
        inbox.hover = hover;
        if inbox.down {
            inbox.touches.push(Touch::Move(at));
            moved = true;
        }
        drop(inbox);
        if moved {
            cx.notify(app);
        }
    });
    let heard = Rc::clone(inbox);
    window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
        let mut inbox = heard.borrow_mut();
        if phase == DispatchPhase::Bubble && std::mem::take(&mut inbox.down) {
            inbox.touches.push(Touch::Up);
            drop(inbox);
            cx.notify(app);
        }
    });
    let (heard, over) = (Rc::clone(inbox), whole.clone());
    window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
        if phase != DispatchPhase::Bubble || !over.is_hovered(window) {
            return;
        }
        let delta = event.delta.pixel_delta(px(row_height));
        let (mut x, mut y) = (-f32::from(delta.x), -f32::from(delta.y));
        // With Shift the wheel goes along the lines.
        if event.modifiers.shift && x == 0.0 {
            (x, y) = (y, 0.0);
        }
        heard.borrow_mut().touches.push(Touch::Wheel(lite::vec2(x, y)));
        cx.notify(app);
        cx.stop_propagation();
    });
}

/// The completion list, over everything: a click on a row picks it.
pub fn list(list: List, view: &View, app: EntityId, cx: &App) -> AnyElement {
    let p = pal();
    let code = ui::code_font(cx);
    let scale = list.scale;
    let rows = list.rows.into_iter().map(|row| {
        let inbox = Rc::clone(&view.inbox);
        let index = row.index;
        // The letters typed stand out in the name they are found in.
        let starts: Vec<(usize, char)> = row.label.char_indices().collect();
        let typed = row.matched.iter().filter_map(|at| {
            let (byte, ch) = starts.get(*at)?;
            let style = HighlightStyle {
                color: Some(p.accent_text),
                ..HighlightStyle::default()
            };
            Some((*byte..byte + ch.len_utf8(), style))
        });
        let label = StyledText::new(row.label.clone()).with_highlights(typed.collect::<Vec<_>>());
        div()
            .id(("completion", index))
            .flex()
            .flex_none()
            .items_center()
            .gap_3()
            .h(px(super::POPUP_ROW.y * scale))
            .px_2()
            .rounded(px(4.0))
            .when(row.selected, |row| row.bg(p.selected))
            .when(!row.selected, |row| row.hover(move |style| style.bg(p.hover)))
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                inbox.borrow_mut().picked = Some(index);
                cx.notify(app);
                cx.stop_propagation();
            })
            .child(
                div()
                    .flex_none()
                    .font_family(code.clone())
                    .text_size(px(13.0 * scale))
                    .text_color(p.text)
                    .child(label),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .font_family(code.clone())
                    .text_size(px(11.5 * scale))
                    .text_color(p.text_dim)
                    .child(row.written),
            )
            .child(
                div()
                    .flex_none()
                    .text_size(px(11.0 * scale))
                    .text_color(p.text_dim)
                    .child(row.source),
            )
    });
    let at = point(px(list.at.x), px(list.at.y));
    deferred(
        anchored().position(at).child(
            div()
                .id("completion-list")
                .occlude()
                .w(px(list.size.x))
                .h(px(list.size.y))
                .p(px(super::POPUP_EDGE - 1.0))
                .flex()
                .flex_col()
                .bg(p.panel)
                .border_1()
                .border_color(p.border)
                .rounded(px(6.0))
                .shadow_md()
                .children(rows),
        ),
    )
    .with_priority(1)
    .into_any_element()
}

/// A tooltip by the pointer: a problem, or the lines an agent took out.
pub fn tip(tip: Tip, cx: &App) -> AnyElement {
    let p = pal();
    let code = ui::code_font(cx);
    let lines = tip.lines.into_iter().map(|line| {
        div()
            .when(tip.code, |line| {
                line.font_family(code.clone())
                    .text_color(hsla(super::ERROR_COLOR))
            })
            .child(line)
    });
    let at = point(px(tip.at.x + 12.0), px(tip.at.y + 16.0));
    deferred(
        anchored().position(at).snap_to_window().child(
            div()
                .max_w(px(600.0))
                .px_2()
                .py_1()
                .bg(p.panel)
                .border_1()
                .border_color(p.border)
                .rounded(px(4.0))
                .shadow_md()
                .text_size(px(12.0))
                .text_color(p.text)
                .children(lines),
        ),
    )
    .with_priority(1)
    .into_any_element()
}

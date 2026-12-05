//! Transient notifications, bottom-right.

use std::time::Duration;

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::*;

use crate::icon;
use crate::lite;
use crate::ui::{self, pal};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Success,
    Error,
}

struct Toast {
    level: Level,
    text: String,
    expires_at: f64,
}

#[derive(Default)]
pub struct Toasts {
    items: Vec<Toast>,
    /// Set on first show; toasts pushed earlier get their timer then.
    now: f64,
}

impl Toasts {
    pub fn push(&mut self, level: Level, text: impl Into<String>) {
        let ttl = if level == Level::Error { 8.0 } else { 4.0 };
        self.items.push(Toast {
            level,
            text: text.into(),
            expires_at: self.now + ttl,
        });
        if self.items.len() > 5 {
            self.items.remove(0);
        }
    }

    pub fn success(&mut self, text: impl Into<String>) {
        self.push(Level::Success, text);
    }

    pub fn error(&mut self, text: impl Into<String>) {
        self.push(Level::Error, text);
    }

    /// Take away the toast at `index`, clicked.
    pub fn dismiss(&mut self, index: usize) {
        if index < self.items.len() {
            self.items.remove(index);
        }
    }

    /// The toasts still up, in the bottom-right corner; `dismiss` gives what a click on the
    /// toast at an index does.
    pub fn render<L>(&mut self, ctx: &lite::Context, dismiss: impl Fn(usize) -> L) -> Option<AnyElement>
    where
        L: Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    {
        self.now = ctx.input(|input| input.time);
        let now = self.now;
        self.items.retain(|toast| toast.expires_at > now);
        if self.items.is_empty() {
            return None;
        }
        // Woken now and then, so that each goes when its time is up.
        ctx.request_repaint_after(Duration::from_millis(500));
        let p = pal();
        let toasts = self.items.iter().enumerate().map(|(index, toast)| {
            let (accent, glyph) = match toast.level {
                Level::Success => (p.success, icon::CHECK_CIRCLE),
                Level::Error => (p.error, icon::WARNING_CIRCLE),
            };
            div()
                .id(("toast", index))
                .flex()
                .items_center()
                .gap_2()
                .max_w(px(380.0))
                .px(px(14.0))
                .py(px(10.0))
                .rounded(px(10.0))
                .border_1()
                .border_color(accent)
                .bg(p.surface)
                .text_color(p.text)
                .shadow_lg()
                .cursor_pointer()
                .occlude()
                .tooltip(|window, cx| Tooltip::new("Click to dismiss").build(window, cx))
                .child(ui::icon(glyph).text_color(accent).text_size(px(16.0)))
                .child(div().min_w_0().child(toast.text.clone()))
                .on_click(dismiss(index))
        });
        let column = div()
            .absolute()
            .right(px(16.0))
            .bottom(px(40.0))
            .flex()
            .flex_col()
            .items_end()
            .gap(px(6.0))
            .children(toasts);
        Some(column.into_any_element())
    }
}

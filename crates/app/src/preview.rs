//! The rendered view of a Markdown file, shown beside its text.

use std::cell::Cell;
use std::rc::Rc;

use codeeditor_core::markdown::{self, Block, Placed, Span};
use codeeditor_core::syntax::{self, Language};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::icon;
use crate::lite::Color32;
use crate::theme;
use crate::ui::{self, hsla, pal};

const LINK: Color32 = Color32::from_rgb(0x4F, 0x9C, 0xE8);
/// Sizes of the six heading levels, at 100 % zoom.
const HEADINGS: [f32; 6] = [28.0, 23.0, 19.0, 16.5, 15.0, 14.0];
const BODY: f32 = 14.5;
/// Width of one level of list nesting, and of the column of bullets.
const NEST: f32 = 20.0;
/// The font of the text around the page.
const TEXT_FONT: &str = ".SystemUIFont";
/// Code within a line, against the text around it.
const INLINE_CODE: f32 = 0.93;
/// Space above the first block of the page.
const TOP_PAD: f32 = 16.0;

/// What the page keeps from one frame to the next: how far it is scrolled, where its
/// blocks were drawn, and whether the user is scrolling it.
#[derive(Default)]
pub struct Page {
    scroll: ScrollHandle,
    hovered: Rc<Cell<bool>>,
    wheeled: Rc<Cell<bool>>,
}

impl Page {
    /// The pointer is over the page.
    pub fn hovered(&self) -> bool {
        self.hovered.get()
    }

    /// The wheel scrolled the page since this was last asked.
    pub fn take_wheeled(&self) -> bool {
        self.wheeled.take()
    }

    /// How far down the page is scrolled.
    pub fn top(&self) -> f32 {
        -f32::from(self.scroll.offset().y)
    }

    pub fn scroll_to(&self, top: f32) {
        self.scroll.set_offset(point(px(0.0), px(-top)));
    }

    /// How high the page shows, and how high it is, as last drawn.
    pub fn heights(&self) -> (f32, f32) {
        let view = f32::from(self.scroll.bounds().size.height);
        (view, view + f32::from(self.scroll.max_offset().y))
    }

    /// Where the block `index` starts below the top of the page, as last drawn: where the
    /// page is scrolled to for the block to show just under the space above the first one.
    pub fn top_of(&self, index: usize) -> Option<f32> {
        let block = self.scroll.bounds_for_item(index)?;
        let page = self.scroll.bounds();
        Some(f32::from(block.origin.y - page.origin.y) + self.top() - TOP_PAD)
    }
}

/// Colours and size of the text being drawn.
#[derive(Clone, Copy)]
struct Ink {
    size: f32,
    text: Hsla,
    strong: Hsla,
    code_fill: Hsla,
}

/// `spans` as text styled run by run.
fn styled(spans: &[Span], ink: Ink, code: &SharedString) -> StyledText {
    let mut text = String::new();
    let mut runs = Vec::with_capacity(spans.len());
    for span in spans {
        let family: SharedString = if span.code {
            code.clone()
        } else {
            TEXT_FONT.into()
        };
        let color = match (span.link, span.bold) {
            (true, _) => hsla(LINK),
            (false, true) => ink.strong,
            (false, false) => ink.text,
        };
        let font = Font {
            weight: if span.bold {
                FontWeight::BOLD
            } else {
                FontWeight::NORMAL
            },
            style: if span.italic {
                FontStyle::Italic
            } else {
                FontStyle::Normal
            },
            ..font(family)
        };
        runs.push(TextRun {
            len: span.text.len(),
            font,
            color,
            background_color: span.code.then_some(ink.code_fill),
            underline: span.link.then_some(UnderlineStyle {
                thickness: px(1.0),
                color: Some(color),
                wavy: false,
            }),
            strikethrough: span.strike.then_some(StrikethroughStyle {
                thickness: px(1.0),
                color: Some(color),
            }),
        });
        text.push_str(&span.text);
    }
    StyledText::new(text).with_runs(runs)
}

/// `spans` as a block of text that wraps. A text has a single size, and code is drawn
/// smaller than the words around it: a line holding code is then laid word by word.
fn wrapped(spans: &[Span], ink: Ink, code: &SharedString) -> Div {
    let block = div().text_size(px(ink.size));
    if !spans.iter().any(|span| span.code) {
        return block.child(styled(spans, ink, code));
    }
    let words = spans.iter().flat_map(|span| {
        span.text.split_inclusive(' ').map(|word| Span {
            text: word.to_owned(),
            ..span.clone()
        })
    });
    let words = words.map(|word| {
        div()
            .when(word.code, |shown| shown.text_size(px(ink.size * INLINE_CODE)))
            .child(styled(std::slice::from_ref(&word), ink, code))
    });
    block.flex().flex_wrap().items_baseline().children(words)
}

/// `text` coloured as the editor colours `language`, a tab as four spaces.
fn code(text: &str, language: &Language, dark: bool, code: &SharedString) -> StyledText {
    let mut written = String::with_capacity(text.len());
    let mut runs = Vec::new();
    let mut start = 0;
    for span in syntax::highlight(text, language) {
        let part = text[start..span.end].replace('\t', "    ");
        start = span.end;
        runs.push(TextRun {
            len: part.len(),
            font: font(code.clone()),
            color: hsla(theme::token_color(span.token, dark)),
            background_color: None,
            underline: None,
            strikethrough: None,
        });
        written.push_str(&part);
    }
    StyledText::new(written).with_runs(runs)
}

/// The page of `blocks`, scrolled as `page` keeps it; `app` is woken when the wheel turns
/// it.
pub fn page(blocks: &[Placed], zoom: f32, page: &Page, app: EntityId, cx: &App) -> Stateful<Div> {
    let (hovered, wheeled) = (Rc::clone(&page.hovered), Rc::clone(&page.wheeled));
    div()
        .id("markdown-preview")
        .size_full()
        .overflow_y_scroll()
        .track_scroll(&page.scroll)
        .px(px(24.0))
        .py(px(TOP_PAD))
        .on_hover(move |over, _, _| hovered.set(*over))
        .on_scroll(move |_, _, cx| {
            wheeled.set(true);
            cx.notify(app);
        })
        .children(blocks_of(blocks, zoom, false, cx))
}

/// [`page`] for a narrow place, such as the answers of the chat: its code small, in a box
/// of limited height.
pub fn compact(blocks: &[Placed], zoom: f32, cx: &App) -> Div {
    div()
        .flex()
        .flex_col()
        .children(blocks_of(blocks, zoom, true, cx))
}

/// A block each: the page scrolls over them and tells where each one is.
fn blocks_of(blocks: &[Placed], zoom: f32, compact: bool, cx: &App) -> Vec<AnyElement> {
    let p = pal();
    let mono = ui::code_font(cx);
    let grey = |level: u8| hsla(Color32::from_rgb(level, level, level));
    let ink = Ink {
        size: BODY * zoom,
        text: grey(if p.dark { 0xCE } else { 0x2C }),
        strong: p.text,
        code_fill: p.surface,
    };
    let text_of = |text: &str, ink: Ink| wrapped(&markdown::inline(text), ink, &mono);
    let mut shown = Vec::with_capacity(blocks.len());
    for (index, (line, block)) in blocks.iter().enumerate() {
        let after = ink.size * 0.7;
        let element = match block {
            Block::Heading { level, text } => {
                let size = HEADINGS[(*level).clamp(1, 6) - 1] * zoom;
                let title = Ink {
                    size,
                    text: p.text,
                    ..ink
                };
                let spans = markdown::inline(text);
                div()
                    .when(index > 0, |heading| heading.pt(px(size * 0.6)))
                    .mb(px(size * 0.35))
                    .pb(px(size * 0.25))
                    .when(*level <= 2, |heading| {
                        heading.border_b_1().border_color(p.border)
                    })
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(wrapped(&spans, title, &mono))
            }
            Block::Paragraph(text) => text_of(text, ink).mb(px(after)),
            Block::Item {
                depth,
                number,
                done,
                text,
            } => {
                let mark = match (done, number) {
                    (Some(true), _) => ui::icon(icon::CHECK_SQUARE),
                    (Some(false), _) => ui::icon(icon::SQUARE),
                    (None, Some(number)) => div().child(format!("{number}.")),
                    (None, None) => div().child("•"),
                };
                div()
                    .flex()
                    .items_start()
                    .mb(px(ink.size * 0.3))
                    .pl(px(*depth as f32 * NEST))
                    .child(
                        mark.flex_none()
                            .w(px(NEST + 4.0))
                            .text_size(px(ink.size))
                            .text_color(p.text_dim),
                    )
                    .child(text_of(text, ink).flex_1().min_w_0())
            }
            Block::Code { language, text } => {
                let size = ink.size * if compact { 0.8 } else { 0.93 };
                let named = if language.is_empty() {
                    "code"
                } else {
                    language
                };
                let copied = text.clone();
                let copy = div()
                    .id(("copy-code", *line))
                    .flex()
                    .items_center()
                    .gap_1()
                    .px_1p5()
                    .rounded(px(4.0))
                    .text_size(px(11.0))
                    .text_color(p.text_dim)
                    .cursor_pointer()
                    .hover(move |style| style.bg(p.hover).text_color(p.text))
                    .tooltip(|window, cx| {
                        component::tooltip::Tooltip::new("Copy the code").build(window, cx)
                    })
                    .on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
                    })
                    .child(ui::icon(icon::COPY))
                    .child("Copy");
                let header = div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .mb_1()
                    .child(div().text_size(px(11.0)).text_color(p.text_dim).child(named.to_owned()))
                    .child(copy);
                let laid = code(text, Language::fenced(language), p.dark, &mono);
                let body = div()
                    .id(("code", *line))
                    .font_family(mono.clone())
                    .text_size(px(size))
                    .whitespace_nowrap()
                    .overflow_x_scroll()
                    // Long code scrolls in its box instead of filling the chat.
                    .when(compact, |body| body.max_h(px(220.0)).overflow_y_scroll())
                    .child(laid);
                div()
                    .mb(px(after))
                    .p(px(if compact { 6.0 } else { 10.0 }))
                    .rounded(px(6.0))
                    .bg(p.surface)
                    .child(header)
                    .child(body)
            }
            Block::Quote(text) => {
                let dim = Ink {
                    text: p.text_dim,
                    ..ink
                };
                text_of(text, dim)
                    .mb(px(after))
                    .pl(px(11.0))
                    .border_l(px(3.0))
                    .border_color(p.border)
            }
            Block::Rule => div()
                .mt(px(ink.size * 0.3))
                .mb(px(ink.size * 0.8))
                .h(px(1.0))
                .bg(p.border),
            Block::Table(rows) => {
                let columns = rows.iter().map(Vec::len).max().unwrap_or(1).max(1);
                let cells = rows.iter().enumerate().flat_map(|(row, cells)| {
                    let ink = Ink {
                        text: if row == 0 { ink.strong } else { ink.text },
                        ..ink
                    };
                    // Every other row is shaded, the cells a row lacks too.
                    let shaded = row % 2 == 1;
                    (0..columns).map(move |column| {
                        let cell = cells.get(column).map_or("", String::as_str);
                        text_of(cell, ink)
                            .px(px(10.0))
                            .py(px(3.5))
                            .when(shaded, |cell| cell.bg(p.surface))
                            .when(row == 0, |cell| cell.font_weight(FontWeight::SEMIBOLD))
                    })
                });
                let cells: Vec<Div> = cells.collect();
                div()
                    .mb(px(after))
                    .grid()
                    // Each column as wide as its widest cell, narrower only to fit the page.
                    .grid_cols_max_content(u16::try_from(columns).unwrap_or(u16::MAX))
                    .overflow_hidden()
                    .children(cells)
            }
        };
        shown.push(element.into_any_element());
    }
    shown
}

/// Where `at` falls among `points`, given as (from, to) pairs growing together: between
/// two of them it is carried over in proportion.
pub fn interpolate(points: impl Iterator<Item = (f32, f32)>, at: f32) -> f32 {
    let mut previous: Option<(f32, f32)> = None;
    for (from, to) in points {
        if at <= from {
            return match previous {
                Some((start, value)) if from > start => {
                    value + (at - start) / (from - start) * (to - value)
                }
                _ => to,
            };
        }
        previous = Some((from, to));
    }
    previous.map_or(0.0, |(_, to)| to)
}

#[cfg(test)]
mod tests {
    use super::interpolate;

    #[test]
    fn positions_carry_over_between_the_two_views() {
        let starts = [(0.0, 0.0), (10.0, 300.0), (20.0, 400.0)];
        let y_of = |line: f32| interpolate(starts.into_iter(), line);
        let line_of = |y: f32| interpolate(starts.into_iter().map(|(line, y)| (y, line)), y);
        assert_eq!(y_of(5.0), 150.0);
        assert_eq!(y_of(15.0), 350.0);
        assert_eq!(y_of(99.0), 400.0);
        assert_eq!(y_of(f32::INFINITY), 400.0);
        assert_eq!(line_of(350.0), 15.0);
        assert_eq!(line_of(y_of(7.5)), 7.5);
        assert_eq!(interpolate(std::iter::empty(), 3.0), 0.0);
    }
}

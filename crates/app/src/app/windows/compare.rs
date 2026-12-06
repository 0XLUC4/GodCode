//! Two texts side by side: a file against its last commit, and the conflicts of a merge
//! in three columns (mine, the result, theirs).

use std::ops::Range;

use codeeditor_core::git;
use codeeditor_core::merge::{self, Choice, Kind};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::super::GodApp;
use super::Frame;
use crate::app::view::Cx;
use crate::lite::Color32;
use crate::ui::{self, pal};

const DIFF_ROW: f32 = 18.0;
const MERGE_ROW: f32 = 20.0;

fn tint(r: u8, g: u8, b: u8, a: u8) -> Hsla {
    ui::hsla(Color32::from_rgba_unmultiplied(r, g, b, a))
}

/// One row of a comparison: the old line on the left, the new one on the right.
fn diff_row(row: &git::Row) -> Div {
    let p = pal();
    let changed = row.old.as_ref().map(|line| &line.1) != row.new.as_ref().map(|line| &line.1);
    let sides = [
        (&row.old, tint(0xF1, 0x4C, 0x4C, 46)),
        (&row.new, tint(0x58, 0xAC, 0x2C, 46)),
    ];
    div()
        .flex()
        .h(px(DIFF_ROW))
        .gap_1()
        .children(sides.into_iter().map(|(side, tint)| {
            let half = div().flex().flex_1().min_w_0().h_full().items_center().overflow_hidden();
            let Some((number, text)) = side else {
                return half.bg(p.surface);
            };
            // A row numbered 0 is the name of a file.
            let number = if *number > 0 { number.to_string() } else { String::new() };
            half.when(changed, |half| half.bg(tint))
                .child(
                    div()
                        .flex_none()
                        .w(px(44.0))
                        .text_right()
                        .text_color(p.text_dim)
                        .child(number),
                )
                .child(div().pl_3().whitespace_nowrap().child(text.clone()))
        }))
}

impl GodApp {
    /// The comparison asked for, the old lines on the left and the new ones on the right.
    pub(super) fn diff_window(&mut self, window: &mut Window, cx: &mut Cx) -> Option<AnyElement> {
        let (name, rows) = self.diff.as_ref()?;
        let title = name.clone();
        let rows = uniform_list(
            "diff-rows",
            rows.len(),
            cx.processor(|this, range: Range<usize>, _, _| {
                let rows = this.diff.as_ref().map_or(&[][..], |(_, rows)| rows);
                rows.get(range).unwrap_or_default().iter().map(diff_row).collect()
            }),
        )
        .flex_1()
        .font_family(ui::code_font(cx));
        let frame = Frame::new("diff-window", title, 1180.0, 640.0).fill();
        Some(self.floating(frame, rows, |app| app.diff = None, window, cx))
    }

    /// The conflicts of a file in three columns: mine, the result, theirs. Each conflict
    /// is settled by a button on its first row; `Apply` writes the result in the file.
    pub(super) fn merge_window(&mut self, window: &mut Window, cx: &mut Cx) -> Option<AnyElement> {
        let merging = self.merging.as_ref()?;
        let count = merge::rows(&merging.parts, &merging.choices).len();
        let left = merge::unresolved(&merging.parts, &merging.choices);
        let all = |id: &'static str, label: &'static str, choice: Choice| {
            ui::button(id, label).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                if let Some(merging) = &mut this.merging {
                    merging.choices.fill(Some(choice));
                }
                cx.notify();
            }))
        };
        let tip = "Write the result in the file; a conflict left open keeps its markers";
        let bar = div()
            .flex()
            .items_center()
            .gap_2()
            .pb_2()
            .border_b_1()
            .border_color(pal().border)
            .child(match left {
                0 => "Every conflict is settled".to_owned(),
                1 => "1 conflict left".to_owned(),
                left => format!("{left} conflicts left"),
            })
            .child(all("merge-mine", "All mine", Choice::Ours))
            .child(all("merge-theirs", "All theirs", Choice::Theirs))
            .child(
                ui::button("merge-apply", "Apply")
                    .tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(tip).build(window, cx)
                    })
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.apply_merge();
                        cx.notify();
                    })),
            );
        let rows = uniform_list(
            "merge-rows",
            count,
            cx.processor(|this, range: Range<usize>, _, cx| this.merge_rows(range, cx)),
        )
        .flex_1()
        .font_family(ui::code_font(cx));
        let body = div().flex().flex_col().flex_1().min_h_0().gap_1().child(bar).child(rows);
        let frame = Frame::new("merge-window", "Merge: mine  |  result  |  theirs", 1280.0, 660.0)
            .fill();
        Some(self.floating(frame, body, |app| app.merging = None, window, cx))
    }

    /// The rows of the merge in `range`.
    fn merge_rows(&mut self, range: Range<usize>, cx: &mut Cx) -> Vec<Div> {
        let Some(merging) = &self.merging else {
            return Vec::new();
        };
        let p = pal();
        let mine = tint(0x3B, 0x82, 0xF6, 44);
        let theirs = tint(0x58, 0xAC, 0x2C, 46);
        let unsettled = tint(0xF1, 0x4C, 0x4C, 46);
        let rows = merge::rows(&merging.parts, &merging.choices);
        let settled = |conflict: usize| merging.choices.get(conflict).copied().flatten().is_some();
        let mut laid = Vec::new();
        for index in range.start..range.end.min(rows.len()) {
            let row = &rows[index];
            let waiting = row.conflict.is_some_and(|conflict| !settled(conflict));
            let tints = match row.kind {
                Kind::Same => [None; 3],
                Kind::Ours => [Some(mine), Some(mine), None],
                Kind::Theirs => [None, Some(theirs), Some(theirs)],
                Kind::Conflict if waiting => [Some(unsettled); 3],
                Kind::Both | Kind::Conflict => [Some(mine), None, Some(theirs)],
            };
            // The first row of a conflict holds what settles it.
            let starts = row
                .conflict
                .filter(|conflict| index == 0 || rows[index - 1].conflict != Some(*conflict));
            let offered = [
                ("Mine", Choice::Ours),
                ("Both", Choice::OursThenTheirs),
                ("Theirs", Choice::Theirs),
            ];
            let texts = [&row.ours, &row.result, &row.theirs];
            let columns = texts.into_iter().zip(tints).zip(offered).map(|((text, tint), (label, choice))| {
                let column = div()
                    .relative()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .items_center()
                    .pl_2()
                    .overflow_hidden()
                    .whitespace_nowrap();
                let column = match (text, tint) {
                    // A side that has no line here.
                    (None, _) => column.bg(p.surface),
                    (Some(text), tint) => column.when_some(tint, Div::bg).child(text.clone()),
                };
                column.when_some(starts, |column, conflict| {
                    let id = SharedString::from(format!("merge-{conflict}-{label}"));
                    column.child(
                        ui::button(id, label)
                            .absolute()
                            .right(px(10.0))
                            .top(px(1.0))
                            .h(px(MERGE_ROW - 2.0))
                            .text_xs()
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                let slot = this
                                    .merging
                                    .as_mut()
                                    .and_then(|merging| merging.choices.get_mut(conflict));
                                if let Some(slot) = slot {
                                    *slot = Some(choice);
                                }
                                cx.notify();
                            })),
                    )
                })
            });
            laid.push(div().flex().h(px(MERGE_ROW)).gap_1().children(columns));
        }
        laid
    }

    /// Write the result of the merge in its file, and close the merge.
    fn apply_merge(&mut self) {
        let Some(merging) = self.merging.take() else {
            return;
        };
        let text = merge::resolved(&merging.parts, &merging.choices);
        match self.tabs.iter_mut().find(|tab| tab.id == merging.tab) {
            Some(tab) => {
                tab.text = text;
                tab.touched();
            }
            None => self.toasts.error("The file was closed: nothing was written"),
        }
    }
}

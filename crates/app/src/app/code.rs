//! The code: editors, split view, find bar, Markdown preview, pictures and the popups
//! of the editor.

use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenuItem};
use gpui_kit::*;

use super::view::Cx;
use super::{Asked, Cmd, GodApp, Keys, hash_of};
use crate::field::Hint;
use crate::lite::{self, Id, Key, Pos2, Rect};
use crate::ui::{self, pal};
use crate::{editor, icon, preview, servers};
use godcode_core::markdown;
use godcode_core::search::Match;

/// Where an editor shows before it was ever laid out: it is shown again once it is.
const UNPLACED: Rect = Rect {
    min: Pos2::ZERO,
    max: Pos2 { x: 800.0, y: 600.0 },
};

impl GodApp {
    /// The editor on the left, or alone.
    pub(super) fn editor_area(&mut self, window: &mut Window, cx: &mut Cx) -> AnyElement {
        // The keys of the quick fixes are theirs before the editor would move its caret.
        self.fixes_keys();
        let area = div().flex().flex_col().flex_1().min_w_0().min_h_0();
        let Some(index) = self.tabs.iter().position(|tab| tab.id == self.left) else {
            let p = pal();
            let hints = [
                "Shift Shift  Search everywhere",
                "Ctrl+Shift+P  Commands",
                "Ctrl+Shift+F  Find in files",
                "Ctrl+J  Terminal",
                "F1  All shortcuts",
            ];
            return area
                .items_center()
                .justify_center()
                .gap_4()
                .bg(p.canvas)
                .text_size(px(15.0))
                .text_color(p.text_dim)
                .children(hints)
                .into_any_element();
        };
        area.child(self.editor_pane(index, false, window, cx))
            .into_any_element()
    }

    /// The second editor: the name of its file, then its text.
    pub(super) fn split_area(&mut self, window: &mut Window, cx: &mut Cx) -> AnyElement {
        let area = div().flex().flex_col().flex_1().min_w_0().min_h_0();
        let shown = self
            .right
            .and_then(|id| self.tabs.iter().position(|tab| tab.id == id));
        let Some(index) = shown else {
            return area.into_any_element();
        };
        let header = div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(26.0))
            .pl(px(10.0))
            .pr_1()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_size(px(12.0))
                    .text_color(pal().text_dim)
                    .child(self.tabs[index].name.clone()),
            )
            .child(
                ui::small_icon_button("close-split", icon::X, "Close the split (Ctrl+\\)")
                    .on_click(Self::on_cmd(Cmd::Split, cx)),
            );
        area.child(header)
            .child(self.editor_pane(index, true, window, cx))
            .into_any_element()
    }

    /// One editor, the `second` one or the first, showing tab `index`. What follows the
    /// caret (completions, signature, documentation, the page of a Markdown file) is for
    /// the editor that has the keyboard.
    fn editor_pane(
        &mut self,
        index: usize,
        second: bool,
        window: &mut Window,
        cx: &mut Cx,
    ) -> AnyElement {
        self.refresh_review(index);
        if self.tabs[index].media.is_some() {
            return self.media_view(index, second, cx);
        }
        let ctx = self.ctx.clone();
        let app = cx.entity_id();
        // The same file in both editors: only one of them has the keyboard.
        let twin = self.right == Some(self.left);
        let front = index == self.active && (!twin || second == self.right_front);
        // Paths are completed in the editor that has the keyboard alone.
        if front {
            self.look_around(index);
        }
        let files: &[String] = if front { &self.around.2 } else { &[] };
        let font_size = self.font_size();
        let current_mark = self.current_match().filter(|_| front);
        let note = self.note.clone().filter(|_| front);
        let (marks, occurrences): (&[Match], &[Match]) = if front {
            (&self.find.matches, &self.occurrences.1)
        } else {
            (&[], &[])
        };
        let language = self.tabs[index].language.name;
        let snippets = self.snippets.get(language).map_or(&[][..], Vec::as_slice);
        let at = self.debug_at.as_ref();
        let stopped = at.filter(|(path, _)| self.tabs[index].path.as_deref() == Some(path));
        let stopped = stopped.map(|(_, line)| *line);
        // What the model would write at the caret shows there, dim, as the hints do: its
        // first line, and how many more Tab would bring.
        let mut hinted = Vec::new();
        let shown = &self.tabs[index];
        if let Some(ghost) = self
            .ghost
            .as_ref()
            .filter(|ghost| front && ghost.tab == shown.id)
        {
            let (line, column) = godcode_core::line_col(&shown.text, ghost.at);
            let (line, column) = (line - 1, column - 1);
            let mut lines = ghost.text.lines();
            let first = lines.next().unwrap_or_default();
            let label = match lines.count() {
                0 => first.to_owned(),
                more => format!("{first} ⏎ +{more} lines"),
            };
            hinted.clone_from(&shown.hints);
            let before = |hint: &Hint| (hint.line, hint.column) <= (line, column);
            let place = hinted.partition_point(before);
            hinted.insert(
                place,
                Hint {
                    line,
                    column,
                    label,
                },
            );
        }
        let root = self.run_root().filter(|_| !self.coverage.is_empty());
        let coverage = match (&self.tabs[index].path, &root) {
            (Some(path), Some(root)) => godcode_core::coverage::of_file(&self.coverage, path, root)
                .map_or(&[][..], |file| &file.lines),
            _ => &[],
        };
        let block_caret = front && self.keys == Keys::Vim && self.vim.mode != godcode_core::modal::Mode::Insert;
        let (minimap, sticky) = (self.minimap, self.sticky);
        let (before, rest) = self.tabs.split_at_mut(index);
        let Some((tab, after)) = rest.split_first_mut() else {
            return div().into_any_element();
        };
        // The other open files, for their words: borrowed, and not the biggest of them.
        let others = before.iter().chain(after.iter());
        let others = others.map(|other| other.text.as_str());
        let others = others.filter(|text| text.len() <= super::OTHER_BYTES);
        let others: Vec<&str> = others.take(super::MAX_OTHERS).collect();
        // The view of this editor is the one put aside: it is brought in to be shown.
        let borrowed = twin && second != tab.in_second;
        if borrowed {
            tab.swap_views(&ctx);
        }
        if !front {
            // It takes the keyboard when clicked, not because it was just opened.
            tab.view.focus = false;
        }
        let unit = tab.indent.unit();
        let conditional: Vec<usize> = tab.conditions.keys().copied().collect();
        let config = editor::Config {
            language: tab.language,
            font_size,
            indent: &unit,
            marks,
            current_mark,
            squiggles: &tab.squiggles,
            // Typing moves the lines: the marks come back with the next save.
            changes: if tab.changes_at == tab.revision {
                &tab.changes
            } else {
                &[]
            },
            occurrences,
            wrap: tab.wrap,
            minimap,
            sticky,
            note: note.as_deref(),
            snippets,
            others: &others,
            files,
            breakpoints: &tab.breakpoints,
            conditional: &conditional,
            stopped,
            coverage,
            hints: match hinted.is_empty() {
                true => &tab.hints,
                false => &hinted,
            },
            folds: tab.folds.as_ref().map(|(stamp, list)| (*stamp, &**list)),
            revision: tab.revision,
            block_caret,
            review: tab.review.as_ref().map(|(_, review)| review),
        };
        let id = tab.editor_id();
        let size = window.viewport_size();
        let screen = Rect::from_min_size(
            Pos2::ZERO,
            lite::vec2(f32::from(size.width), f32::from(size.height)),
        );
        let mut measure = editor::Measure::new(window, cx, font_size);
        let mut frame = editor::Frame {
            rect: tab.view.bounds().unwrap_or(UNPLACED),
            screen,
            measure: &mut measure,
        };
        tab.view.take_focus(&ctx, id, window, cx);
        let mut output = editor::show(&ctx, id, &mut tab.text, &config, &mut tab.view, &mut frame);
        tab.view.give_focus(&ctx, id, window, cx);

        // What the editor draws, with its list and its tooltip over everything.
        let name = (if second { "editor-second" } else { "editor-first" }, tab.id);
        let row = (font_size * 1.35).round();
        let list = output.list.take();
        let tip = output.tip.take();
        let element = editor::element(name, &tab.view, &mut output, &ctx, app, row)
            .children(list.map(|list| editor::list_element(list, &tab.view, app, cx)))
            .children(tip.map(|tip| editor::tip_element(tip, cx)))
            .context_menu(editor_menu(cx.entity().downgrade()))
            .into_any_element();

        if output.changed {
            tab.touched();
        }
        // Lines typed or erased above a breakpoint take it along: it stays on its code.
        let grown = output.lines as isize - tab.lines as isize;
        let known = std::mem::replace(&mut tab.lines, output.lines) != 0;
        if let (true, true, Some(((line, _), _))) = (output.changed, known, output.places) {
            // The caret ends under what was typed, or where what was erased began.
            let edited = (line - 1).saturating_sub(grown.max(0) as usize);
            if grown != 0
                && super::move_stops(&mut tab.breakpoints, &mut tab.conditions, edited, grown)
                && let (Some(session), Some(path)) = (&mut self.debug, &tab.path)
            {
                session.set_breakpoints(path, &super::stops_of(tab));
            }
        }
        if let Some(selection) = output.selection.clone() {
            // Moved by hand: there is nothing to shrink back to any more.
            if selection != tab.selection {
                tab.grown.clear();
            }
            tab.selection = selection;
        }
        let focused = output.focused;
        if let Some(line) = output.gutter {
            super::toggle_breakpoint_of(tab, &mut self.debug, line);
        }
        if !front {
            if focused {
                self.active = index;
                if twin {
                    self.right_front = second;
                }
            } else if borrowed {
                tab.swap_views(&ctx);
            }
            return element;
        }
        self.top_line = output.top_line;
        self.caret_pos = output.caret_pos;
        // Where the caret is, as the editor knows it: not looked for in the text again.
        if let Some((start, end)) = output.places {
            let at = (tab.id, tab.revision, tab.selection.clone());
            self.caret_place = (at, start, end);
        }
        self.editor_focused = focused;
        // After a letter, a dot or a colon, the language server says what can follow; after
        // a bracket or a comma, which argument is being written.
        let caret = tab.selection.start;
        let typed = output.changed && tab.selection.is_empty();
        // A completion just picked is not typing: asking again would have the server
        // forget the list it is about to be asked about.
        let typed = typed && tab.view.accepted.is_none();
        // The char before the caret is for the language server: looked for only when
        // something was typed in a file one of them knows.
        let served = tab
            .path
            .as_deref()
            .is_some_and(|path| self.servers.serves(path));
        let before = (typed && served)
            .then(|| {
                tab.text[..godcode_core::byte_index(&tab.text, caret)]
                    .chars()
                    .next_back()
            })
            .flatten();
        let completes =
            typed && before.is_some_and(|ch| ch.is_alphanumeric() || "_.:".contains(ch));
        let calls = typed && matches!(before, Some('(' | ','));
        if typed && before == Some(')') {
            self.signature = None;
        }
        if completes || calls {
            let (id, revision) = (tab.id, tab.revision);
            self.sync_server(&ctx);
            let place = self.tabs.get(self.active).and_then(|tab| {
                let (line, column) = servers::position(&tab.text, caret);
                Some((tab.path.clone()?, line, column))
            });
            if let Some((path, line, column)) = place {
                if completes && let Some(asked) = self.servers.completion(&path, line, column) {
                    let completion = Asked::Completion {
                        tab: id,
                        revision,
                        caret,
                    };
                    self.asked.insert(asked, completion);
                }
                if calls && let Some(asked) = self.servers.signature(&path, line, column) {
                    self.asked.insert(asked, Asked::Signature(line));
                }
            }
        }
        self.import_for_accepted(&ctx);
        if let Some(at) = output.jump {
            self.go_to_declaration(&ctx, Some(at));
        }
        self.rest_pointer(&ctx, output.pointed);
        element
    }

    /// Find and replace in the file in front.
    pub(super) fn find_bar(&mut self, window: &mut Window, cx: &mut Cx) -> AnyElement {
        let p = pal();
        let (query_id, replace_id) = (Id::new("find-query"), Id::new("find-replace"));
        let query = self.fields.bind(
            query_id,
            &mut self.find.query,
            window,
            cx,
            |state| state.placeholder("Find"),
            |app| &mut app.fields,
        );
        let replace = self.fields.bind(
            replace_id,
            &mut self.find.replace,
            window,
            cx,
            |state| state.placeholder("Replace"),
            |app| &mut app.fields,
        );
        if std::mem::take(&mut self.find.focus) {
            self.fields.focus(query_id, window, cx);
        }
        if self.fields.news(query_id).entered {
            self.click(Cmd::FindNext, cx);
            self.find.focus = true;
        }
        if self.fields.news(replace_id).entered {
            self.click(Cmd::ReplaceOne, cx);
        }
        let count = match (self.current_match(), self.find.matches.len()) {
            (_, 0) if self.find.query.is_empty() => String::new(),
            (_, 0) => "No results".to_owned(),
            (Some(index), total) => format!("{} of {total}", index + 1),
            (None, total) => format!("{total} found"),
        };
        let options = &self.find.options;
        let toggles: [(&'static str, &'static str, bool, fn(&mut GodApp) -> &mut bool); 3] = [
            (icon::TEXT_AA, "Match case", options.match_case, |app| {
                &mut app.find.options.match_case
            }),
            (icon::TEXT_T, "Whole word", options.whole_word, |app| {
                &mut app.find.options.whole_word
            }),
            (icon::ASTERISK, "Regular expression", options.regex, |app| {
                &mut app.find.options.regex
            }),
        ];
        let toggles = toggles.map(|(glyph, tip, on, option)| {
            ui::toggle_button(tip, glyph, tip, on).on_click(cx.listener(move |this, _, _, cx| {
                let on = option(this);
                *on = !*on;
                cx.notify();
            }))
        });
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .px_3()
            .py(px(5.0))
            .bg(p.surface)
            .border_b_1()
            .border_color(p.border)
            .child(div().w(px(220.0)).child(ui::input(&query)))
            .child(
                div()
                    .w(px(84.0))
                    .px_2()
                    .text_size(px(13.0))
                    .text_color(p.text_dim)
                    .child(count),
            )
            .children(toggles)
            .child(
                ui::icon_button("find-previous", icon::ARROW_UP, "Previous (Shift+F3)")
                    .on_click(Self::on_cmd(Cmd::FindPrevious, cx)),
            )
            .child(
                ui::icon_button("find-next", icon::ARROW_DOWN, "Next (F3)")
                    .on_click(Self::on_cmd(Cmd::FindNext, cx)),
            )
            .child(div().w(px(180.0)).ml(px(10.0)).child(ui::input(&replace)))
            .child(ui::button("replace-one", "Replace").on_click(Self::on_cmd(Cmd::ReplaceOne, cx)))
            .child(
                ui::button("replace-all", "Replace all")
                    .on_click(Self::on_cmd(Cmd::ReplaceAll, cx)),
            )
            .child(div().flex_1())
            .child(
                ui::icon_button("close-find", icon::X, "Close (Esc)")
                    .on_click(Self::on_cmd(Cmd::CloseFind, cx)),
            )
            .into_any_element()
    }

    /// The page of the Markdown file in front, scrolling with its text.
    pub(super) fn preview_panel(&mut self, _window: &mut Window, cx: &mut Cx) -> AnyElement {
        let p = pal();
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return div().into_any_element();
        };
        let key = hash_of((tab.id, tab.revision));
        if self.blocks.0 != key {
            self.blocks = (key, markdown::blocks(&tab.text));
        }
        // Where each block was drawn last time; the end of the text is the end of the page.
        let page = &self.preview_page;
        let (view, height) = page.heights();
        let mut starts: Vec<(f32, f32)> = self
            .blocks
            .1
            .iter()
            .enumerate()
            .filter_map(|(index, (line, _))| Some((*line as f32, page.top_of(index)?)))
            .collect();
        starts.push((tab.text.split('\n').count() as f32, height));
        // The view being scrolled leads, the other one follows it. Under the pointer, the
        // page is the user's: it follows the code only from elsewhere, else it would jump
        // back to where the code could follow it.
        let hovered = page.hovered();
        if page.take_wheeled() && hovered {
            let lines = starts.iter().map(|(line, y)| (*y, *line));
            tab.view.scroll_to_line = Some(preview::interpolate(lines, page.top()));
        }
        // It follows the code when the code scrolls, not when the pointer leaves the page.
        let moved = self.preview_top != Some(self.top_line);
        self.preview_top = Some(self.top_line);
        if !hovered && moved {
            let wanted = preview::interpolate(starts.iter().copied(), self.top_line);
            // Never past the last screenful of the page.
            page.scroll_to(wanted.min((height - view).max(0.0)));
        }
        self.preview_starts = starts;
        // Beside the code, never so wide it leaves no room for it.
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(240.0))
            .max_w(px(560.0))
            .min_h_0()
            .bg(p.bg)
            .border_l_1()
            .border_color(p.border)
            .child(preview::page(&self.blocks.1, self.zoom, page, cx.entity_id(), cx))
            .into_any_element()
    }

    /// The dialogs and windows of this part that are open, over everything else.
    pub(super) fn code_overlays(
        &mut self,
        window: &mut Window,
        cx: &mut Cx,
        out: &mut Vec<AnyElement>,
    ) {
        out.extend(self.documentation_window(cx));
        out.extend(self.tip_window(cx));
        out.extend(self.fixes_dialog(cx));
        out.extend(self.signature_window(cx));
        self.place_player(window);
    }

    /// The call being written: its parameters, the one at the caret underlined, over it.
    fn signature_window(&self, cx: &Cx) -> Option<AnyElement> {
        let (Some((_, label, active)), Some(caret)) = (&self.signature, self.caret_pos) else {
            return None;
        };
        let p = pal();
        let chars: Vec<(usize, char)> = label.char_indices().collect();
        let byte = |at: usize| chars.get(at).map_or(label.len(), |(byte, _)| *byte);
        let (from, to) = active.unwrap_or((0, 0));
        let (from, to) = (byte(from), byte(to.max(from)));
        let typed = HighlightStyle {
            color: Some(p.text),
            underline: Some(UnderlineStyle {
                thickness: px(1.0),
                color: Some(p.text),
                wavy: false,
            }),
            ..HighlightStyle::default()
        };
        let text = StyledText::new(label.clone()).with_highlights([(from..to, typed)]);
        let font_size = self.font_size();
        let at = point(px(caret.x), px(caret.y - font_size * 1.6));
        let window = div()
            .px_2()
            .py_1()
            .bg(p.panel)
            .border_1()
            .border_color(p.border)
            .rounded(px(6.0))
            .shadow_md()
            .font_family(ui::code_font(cx))
            .text_size(px(font_size * 0.93))
            .text_color(p.text_dim)
            .whitespace_nowrap()
            .child(text);
        let placed = anchored().anchor(Anchor::BottomLeft).position(at).child(window);
        Some(deferred(placed).with_priority(2).into_any_element())
    }

    /// The documentation of the name under the pointer, next to it.
    fn tip_window(&self, cx: &Cx) -> Option<AnyElement> {
        let (_, pointer, blocks) = self.tip.as_ref()?;
        let p = pal();
        let at = point(px(pointer.x + 12.0), px(pointer.y + 18.0));
        let window = div()
            .max_w(px(520.0))
            .px_3()
            .py_2()
            .bg(p.panel)
            .border_1()
            .border_color(p.border)
            .rounded(px(6.0))
            .shadow_md()
            .child(preview::compact(blocks, self.zoom, cx));
        let placed = anchored().position(at).snap_to_window().child(window);
        Some(deferred(placed).with_priority(2).into_any_element())
    }

    /// The documentation the language server answered, in a window of its own.
    fn documentation_window(&mut self, cx: &mut Cx) -> Option<AnyElement> {
        if self.ctx.input(|input| input.key_pressed(Key::Escape)) {
            self.documentation = None;
        }
        let blocks = self.documentation.as_ref()?;
        let close = cx.listener(|this, _, _, cx| {
            this.documentation = None;
            cx.notify();
        });
        let dismiss = dismiss(cx, |this| this.documentation = None);
        let body = div()
            .id("documentation-body")
            .max_h(px(420.0))
            .overflow_y_scroll()
            .child(preview::compact(blocks, self.zoom, cx));
        let dialog = ui::dialog("documentation", "", 560.0, dismiss)
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Documentation"),
                    )
                    .child(ui::small_icon_button("close-documentation", icon::X, "Close (Esc)").on_click(close)),
            )
            .child(body);
        Some(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .child(dialog)
                .into_any_element(),
        )
    }

    /// Up, Down, Enter and Escape choose among the quick fixes while they are open.
    fn fixes_keys(&mut self) {
        let Some((actions, selected)) = &mut self.fixes else {
            return;
        };
        let none = lite::Modifiers::NONE;
        let (up, down, enter, escape) = self.ctx.input_mut(|input| {
            (
                input.consume_key(none, Key::ArrowUp),
                input.consume_key(none, Key::ArrowDown),
                input.consume_key(none, Key::Enter),
                input.consume_key(none, Key::Escape),
            )
        });
        *selected = (*selected + usize::from(down)).min(actions.len().saturating_sub(1));
        *selected = selected.saturating_sub(usize::from(up));
        let chosen = *selected;
        if escape {
            self.fixes = None;
        } else if enter {
            self.carry_out_fix(chosen);
        }
    }

    /// Make the quick fix `index`, and let the server do the rest of it.
    fn carry_out_fix(&mut self, index: usize) {
        let Some((actions, _)) = self.fixes.take() else {
            return;
        };
        let Some(action) = actions.get(index) else {
            return;
        };
        let ctx = self.ctx.clone();
        self.apply_edits(&ctx, &action.files);
        // The rest is the server's to do, on the text as it now is.
        self.sync_server(&ctx);
        let front = self.tabs.get(self.active);
        if let Some(path) = front.and_then(|tab| tab.path.clone()) {
            self.servers.carry_out(&path, action);
        }
        self.toasts.success(action.title.clone());
    }

    /// What the language server offers to fix at the caret.
    fn fixes_dialog(&mut self, cx: &mut Cx) -> Option<AnyElement> {
        let (actions, selected) = self.fixes.as_ref()?;
        let rows = actions.iter().enumerate().map(|(index, action)| {
            ui::list_row(("quick-fix", index), index == *selected)
                .h(px(28.0))
                .rounded(px(6.0))
                .child(ui::icon(icon::LIGHTBULB))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .child(action.title.clone()),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.carry_out_fix(index);
                    cx.notify();
                }))
        });
        let close = |this: &mut GodApp| this.fixes = None;
        let dialog = ui::dialog("quick-fixes", "Quick fixes", 520.0, dismiss(cx, close));
        Some(ui::backdrop(dialog.children(rows), dismiss(cx, close)).into_any_element())
    }
}

/// A listener that closes a dialog of `cx` with `close`.
fn dismiss(cx: &Cx, close: fn(&mut GodApp)) -> impl Fn(&mut Window, &mut App) + 'static {
    let app = cx.entity().downgrade();
    move |_, cx| {
        let _ = app.update(cx, |this, cx| {
            close(this);
            cx.notify();
        });
    }
}

/// The menu of a right click in an editor: its commands run in `app`.
fn editor_menu(
    app: WeakEntity<GodApp>,
) -> impl Fn(
    gpui_kit::component::menu::PopupMenu,
    &mut Window,
    &mut gpui_kit::Context<gpui_kit::component::menu::PopupMenu>,
) -> gpui_kit::component::menu::PopupMenu
+ 'static {
    move |mut menu, _, _| {
        menu = menu.min_w(px(260.0));
        for entry in super::EDITOR_MENU {
            let Some(spec) = entry.and_then(super::spec_of) else {
                menu = menu.separator();
                continue;
            };
            let (cmd, app) = (spec.cmd, app.clone());
            let item = PopupMenuItem::element(move |_, _| {
                div()
                    .flex()
                    .w_full()
                    .gap_6()
                    .justify_between()
                    .child(spec.label)
                    .child(ui::dim(spec.shortcut))
            })
            .on_click(move |_, _, cx| {
                let _ = app.update(cx, |app, cx| app.click(cmd, cx));
            });
            menu = menu.item(item);
        }
        menu
    }
}

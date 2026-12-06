//! Developer toolbox, regex lab, coding time and the memory CodeEditor uses: the small tools
//! people otherwise look for on websites or in extensions.

use codeeditor_core::activity::{self, Activity};
use codeeditor_core::regex_lab::{self, Flags};
use codeeditor_core::toolbox;
use gpui_kit::component::radio::Radio;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, Div, FontWeight, HighlightStyle, InteractiveElement as _,
    IntoElement, ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledText, Window, div, px, relative,
};

use super::view::Cx;
use super::windows::{Frame, checkbox, code, error, grid};
use super::*;
use crate::ui::{self, pal};

/// Without a key, a click or a scroll for this long, the time stops counting.
const IDLE_AFTER: f64 = 120.0;
/// Seconds of coding gathered before they are added to the record.
const FLUSH_EVERY: f64 = 5.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tool {
    Jwt,
    Base64,
    Url,
    Json,
    Time,
    Uuid,
    Hash,
}

impl Tool {
    const ALL: [Tool; 7] = [
        Tool::Jwt,
        Tool::Base64,
        Tool::Url,
        Tool::Json,
        Tool::Time,
        Tool::Uuid,
        Tool::Hash,
    ];

    fn title(self) -> &'static str {
        match self {
            Tool::Jwt => "JWT",
            Tool::Base64 => "Base64",
            Tool::Url => "URL",
            Tool::Json => "JSON",
            Tool::Time => "Unix time",
            Tool::Uuid => "UUID",
            Tool::Hash => "Hash",
        }
    }
}

struct Toolbox {
    tool: Tool,
    input: String,
    /// Encode (true) or decode; for JSON: pretty (true) or minified.
    forward: bool,
    uuids: Vec<String>,
}

struct RegexLab {
    pattern: String,
    flags: Flags,
    text: String,
    replacement: String,
}

pub(super) struct Power {
    toolbox: Option<Toolbox>,
    regex: Option<RegexLab>,
    time_open: bool,
    pub(super) activity: Activity,
    /// Until when what is done counts as coding (egui time).
    active_until: f64,
    last_frame: f64,
    gathered: f64,
    /// Bytes of memory in use, and when they were read.
    pub(super) memory: Option<u64>,
    memory_read: f64,
}

impl Power {
    pub(super) fn load(saved: Option<String>) -> Self {
        Self {
            toolbox: None,
            regex: None,
            time_open: false,
            activity: saved.map(|text| Activity::parse(&text)).unwrap_or_default(),
            active_until: 0.0,
            last_frame: 0.0,
            gathered: 0.0,
            memory: None,
            memory_read: f64::NEG_INFINITY,
        }
    }
}

/// Today in the time of this computer, `YYYY-MM-DD`.
fn local_date() -> String {
    #[cfg(windows)]
    {
        #[repr(C)]
        #[derive(Default)]
        struct SystemTime {
            year: u16,
            month: u16,
            day_of_week: u16,
            day: u16,
            hour: u16,
            minute: u16,
            second: u16,
            milliseconds: u16,
        }
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetLocalTime(time: *mut SystemTime);
        }
        let mut now = SystemTime::default();
        // SAFETY: GetLocalTime only writes the struct it is given, which lives here.
        unsafe { GetLocalTime(&mut now) };
        format!("{:04}-{:02}-{:02}", now.year, now.month, now.day)
    }
    #[cfg(not(windows))]
    {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |time| time.as_secs() as i64);
        toolbox::timestamp_to_date(now)[..10].to_owned()
    }
}

/// Memory this program uses (its working set), when the system tells.
fn memory_in_use() -> Option<u64> {
    #[cfg(windows)]
    {
        #[repr(C)]
        #[derive(Default)]
        struct Counters {
            cb: u32,
            page_fault_count: u32,
            peak_working_set: usize,
            working_set: usize,
            quota_peak_paged_pool: usize,
            quota_paged_pool: usize,
            quota_peak_non_paged_pool: usize,
            quota_non_paged_pool: usize,
            pagefile: usize,
            peak_pagefile: usize,
        }
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentProcess() -> *mut std::ffi::c_void;
            fn K32GetProcessMemoryInfo(
                process: *mut std::ffi::c_void,
                counters: *mut Counters,
                size: u32,
            ) -> i32;
        }
        let mut counters = Counters {
            cb: std::mem::size_of::<Counters>() as u32,
            ..Counters::default()
        };
        // SAFETY: the pseudo handle of this process needs no closing; the struct is ours and
        // its size is given.
        let done =
            unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.cb) };
        (done != 0).then_some(counters.working_set as u64)
    }
    #[cfg(not(windows))]
    {
        None
    }
}

fn looks_like_base64(text: &str) -> bool {
    let text = text.trim();
    text.len() >= 4
        && !text.contains(' ')
        && toolbox::base64_decode(text).is_ok_and(|bytes| String::from_utf8(bytes).is_ok())
}

/// The `count` days that end today, oldest first.
fn last_days(count: usize) -> Vec<String> {
    let today = toolbox::date_to_timestamp(&local_date()).unwrap_or(0);
    (0..count)
        .rev()
        .map(|back| toolbox::timestamp_to_date(today - back as i64 * 86_400)[..10].to_owned())
        .collect()
}

impl GodApp {
    fn selected_text(&self) -> String {
        self.tabs
            .get(self.active)
            .filter(|tab| !tab.selection.is_empty())
            .map(|tab| {
                tab.text
                    .chars()
                    .skip(tab.selection.start)
                    .take(tab.selection.len())
                    .collect()
            })
            .unwrap_or_default()
    }

    // ------------------------------------------------------------ coding time and memory

    /// Count the time spent while keys, clicks or scrolls come in; read the memory now and then.
    pub(super) fn track_activity(&mut self, ctx: &Context) {
        let (now, acting, focused) = ctx.input(|input| {
            let acting = input.events.iter().any(|event| {
                matches!(
                    event,
                    crate::lite::Event::Key { .. }
                        | crate::lite::Event::Text(_)
                        | crate::lite::Event::Paste(_)
                        | crate::lite::Event::PointerButton { .. }
                        | crate::lite::Event::MouseWheel { .. }
                )
            });
            (input.time, acting, input.focused)
        });
        if acting && focused {
            self.power.active_until = now + IDLE_AFTER;
        }
        let step = (now - self.power.last_frame).clamp(0.0, 5.0);
        self.power.last_frame = now;
        let coding = focused && now < self.power.active_until && !self.tabs.is_empty();
        if coding {
            self.power.gathered += step;
        }
        if self.power.gathered >= FLUSH_EVERY || (!coding && self.power.gathered >= 1.0) {
            let project = self
                .folder()
                .and_then(|root| {
                    root.file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                })
                .unwrap_or_else(|| "No folder".to_owned());
            let language = self
                .tabs
                .get(self.active)
                .map_or("Other", |tab| tab.language.name);
            let seconds = self.power.gathered as u64;
            self.power.gathered -= seconds as f64;
            self.power
                .activity
                .add(&local_date(), &project, language, seconds);
        }
        if now - self.power.memory_read > 2.0 {
            self.power.memory_read = now;
            self.power.memory = memory_in_use();
        }
    }

    pub(super) fn open_time(&mut self) {
        self.power.time_open = true;
    }

    // ------------------------------------------------------------ toolbox

    pub(super) fn open_toolbox(&mut self) {
        let selected = self.selected_text();
        // A selection that looks like a token or a date opens on the tool that reads it.
        let tool = match selected.trim() {
            text if text.matches('.').count() == 2 && text.starts_with("eyJ") => Tool::Jwt,
            text if text.starts_with('{') || text.starts_with('[') => Tool::Json,
            text if !text.is_empty() && text.chars().all(|ch| ch.is_ascii_digit()) => Tool::Time,
            text if text.contains('%') => Tool::Url,
            _ => Tool::Base64,
        };
        // Text that already is encoded is decoded first.
        let encoded = match tool {
            Tool::Url => true,
            Tool::Base64 => looks_like_base64(&selected),
            _ => false,
        };
        let forward = !encoded;
        self.power.toolbox = Some(Toolbox {
            tool,
            input: selected,
            forward,
            uuids: Vec::new(),
        });
    }

    // ------------------------------------------------------------ regex lab

    pub(super) fn open_regex(&mut self) {
        let selected = self.selected_text();
        let text = if selected.is_empty() {
            "Ada Lovelace <ada@math.org>, born 1815-12-10\nAlan Turing <alan@bletchley.uk>, born 1912-06-23".to_owned()
        } else {
            selected
        };
        self.power.regex = Some(RegexLab {
            pattern: r"(?P<user>\w+)@(?P<host>[\w.]+)".to_owned(),
            flags: Flags::default(),
            text,
            replacement: String::new(),
        });
    }

    // ------------------------------------------------------------ the windows

    pub(super) fn time_window(&mut self, window: &mut Window, cx: &mut Cx) -> Option<AnyElement> {
        if !self.power.time_open {
            return None;
        }
        let p = pal();
        let days = last_days(14);
        let week = &days[days.len() - 7..];
        let month = last_days(30);
        let activity = &self.power.activity;
        let today = activity.day_total(days.last().map_or("", String::as_str));
        let this_week: u64 = activity.totals(week).iter().map(|(_, seconds)| seconds).sum();
        let big = |seconds: u64, label: &'static str| {
            div()
                .flex()
                .items_end()
                .gap_2()
                .child(
                    div()
                        .text_size(px(26.0))
                        .font_weight(FontWeight::BOLD)
                        .child(activity::duration(seconds)),
                )
                .child(ui::dim(label).pb_1())
        };
        // Fourteen bars, one per day.
        let totals = activity.totals(&days);
        let most = totals.iter().map(|(_, seconds)| *seconds).max().unwrap_or(0).max(1);
        let height = 110.0;
        let last = totals.len().saturating_sub(1);
        let bars = totals.iter().enumerate().map(|(index, (date, seconds))| {
            let fill = match index == last {
                true => p.accent,
                false => ui::alpha(p.accent, 0.55),
            };
            let bar = height * (*seconds as f32 / most as f32);
            let tip = format!("{date}: {}", activity::duration(*seconds));
            div()
                .id(("time-day", index))
                .flex()
                .flex_col()
                .flex_1()
                .items_center()
                .tooltip(tooltip(tip))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .justify_end()
                        .w(relative(0.6))
                        .h(px(height))
                        .child(div().h(px(bar)).rounded(px(3.0)).bg(fill)),
                )
                .child(ui::dim(date[8..].to_owned()).text_xs().pt_1())
        });
        let lists = [
            ("PROJECTS, 30 DAYS", activity.by_project(&month)),
            ("LANGUAGES, 30 DAYS", activity.by_language(&month)),
        ];
        let columns = lists.into_iter().map(|(title, list)| {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .gap_1()
                .child(ui::heading(title))
                .when(list.is_empty(), |column| column.child("Nothing yet"))
                .children(list.into_iter().take(8).map(|(name, seconds)| {
                    div()
                        .flex()
                        .gap_2()
                        .child(name)
                        .child(ui::dim(activity::duration(seconds)))
                }))
        });
        let body = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().flex().gap_6().child(big(today, "today")).child(big(this_week, "these 7 days")))
            .child(ui::dim(
                "Counted while you type, click or scroll in CodeEditor; kept on this computer only.",
            ))
            .child(div().flex().pt_2().children(bars))
            .child(div().flex().gap_4().pt_2().children(columns));
        let frame = Frame::new("time-window", "Coding time", 640.0, 520.0).glyph(icon::TIMER);
        Some(self.floating(frame, body, |app| app.power.time_open = false, window, cx))
    }

    pub(super) fn toolbox_window(&mut self, window: &mut Window, cx: &mut Cx) -> Option<AnyElement> {
        let shown = self.power.toolbox.as_mut()?;
        if shown.tool == Tool::Uuid && shown.uuids.is_empty() {
            shown.uuids.push(toolbox::uuid_v4());
        }
        let p = pal();
        let tools = div().flex().flex_wrap().gap_1().children(Tool::ALL.map(|tool| {
            let chosen = shown.tool == tool;
            ui::button(("tool", tool as usize), tool.title())
                .when(chosen, |button| button.bg(p.selected).border_color(p.accent))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if let Some(shown) = &mut this.power.toolbox {
                        shown.tool = tool;
                    }
                    cx.notify();
                }))
        }));
        let mut body = div().flex().flex_col().gap_2().child(tools);
        let switch = match shown.tool {
            Tool::Base64 | Tool::Url => Some(("Encode", "Decode")),
            Tool::Json => Some(("Pretty", "Minify")),
            _ => None,
        };
        if let Some((on, off)) = switch {
            let radio = |id: &'static str, label: &'static str, forward: bool| {
                Radio::new(id)
                    .label(label)
                    .checked(shown.forward == forward)
                    .on_click(cx.listener(move |this, _: &bool, _, cx| {
                        if let Some(shown) = &mut this.power.toolbox {
                            shown.forward = forward;
                        }
                        cx.notify();
                    }))
            };
            body = body.child(
                div()
                    .flex()
                    .gap_4()
                    .child(radio("toolbox-forward", on, true))
                    .child(radio("toolbox-back", off, false)),
            );
        }
        if shown.tool == Tool::Uuid {
            let more = |count: usize| {
                cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if let Some(shown) = &mut this.power.toolbox {
                        for _ in 0..count {
                            shown.uuids.insert(0, toolbox::uuid_v4());
                        }
                    }
                    cx.notify();
                })
            };
            body = body.child(
                div()
                    .flex()
                    .gap_2()
                    .child(ui::icon_text_button("uuid-one", icon::PLUS, "New UUID").on_click(more(1)))
                    .child(ui::button("uuid-ten", "Ten more").on_click(more(10))),
            );
            let text = shown.uuids.join("\n");
            let output = self.output_box(Ok(text), window, cx);
            let frame = Frame::new("toolbox-window", "Developer toolbox", 720.0, 560.0).glyph(icon::TOOLBOX);
            return Some(self.floating(frame, body.child(output), |app| app.power.toolbox = None, window, cx));
        }
        if shown.tool == Tool::Time {
            body = body.child(div().flex().child(ui::icon_text_button("time-now", icon::CLOCK, "Now").on_click(
                cx.listener(|this, _: &ClickEvent, _, cx| {
                    let now = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(0, |time| time.as_secs());
                    if let Some(shown) = &mut this.power.toolbox {
                        shown.input = now.to_string();
                    }
                    cx.notify();
                }),
            )));
        }
        let hint = match shown.tool {
            Tool::Jwt => "Paste a token: eyJhbGciOi…",
            Tool::Time => "A Unix time (1760450000) or a date (2026-10-14 16:30)",
            Tool::Hash => "Text to hash",
            _ => "Text",
        };
        // One field per tool, so that each shows its own hint; the text goes from one to the next.
        let input = self.fields.bind_area(
            Id::new(("toolbox-in", shown.tool as usize)),
            &mut shown.input,
            window,
            cx,
            |state| state.placeholder(hint).rows(5),
            |app| &mut app.fields,
        );
        body = body.child(ui::textarea(&input).h(px(140.0)).font_family(ui::code_font(cx)));
        if !shown.input.trim().is_empty() {
            let result = tool_result(shown.tool, shown.forward, &shown.input);
            body = body.child(self.output_box(result, window, cx));
        }
        let frame = Frame::new("toolbox-window", "Developer toolbox", 720.0, 560.0).glyph(icon::TOOLBOX);
        Some(self.floating(frame, body, |app| app.power.toolbox = None, window, cx))
    }

    /// What a tool gave, to read and copy; an error in its colour.
    fn output_box(&mut self, result: Result<String, String>, window: &mut Window, cx: &mut Cx) -> Div {
        let p = pal();
        let (mut text, failed) = match result {
            Ok(text) => (text, false),
            Err(err) => (err, true),
        };
        let copied = text.clone();
        let copy = (!failed && !text.is_empty()).then(|| {
            ui::small_icon_button("toolbox-copy", icon::COPY, "Copy").on_click(move |_, _, cx| {
                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(copied.clone()));
            })
        });
        // Selectable, so that a part can be copied; written again each frame, so it
        // cannot be changed.
        let state = self.fields.bind_area(
            Id::new("toolbox-out"),
            &mut text,
            window,
            cx,
            |state| state.rows(6),
            |app| &mut app.fields,
        );
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(div().flex().items_center().gap_1().child(ui::dim("Result")).children(copy))
            .child(
                ui::textarea(&state)
                    .readonly(true)
                    .h(px(200.0))
                    .font_family(ui::code_font(cx))
                    .text_color(if failed { p.error } else { p.text }),
            )
    }

    pub(super) fn regex_window(&mut self, window: &mut Window, cx: &mut Cx) -> Option<AnyElement> {
        let shown = self.power.regex.as_mut()?;
        let pattern = self.fields.bind(
            Id::new("regex-pattern"),
            &mut shown.pattern,
            window,
            cx,
            |state| state.placeholder("Regular expression"),
            |app| &mut app.fields,
        );
        let text = self.fields.bind_area(
            Id::new("regex-text"),
            &mut shown.text,
            window,
            cx,
            |state| state.rows(6),
            |app| &mut app.fields,
        );
        let replacement = self.fields.bind(
            Id::new("regex-replacement"),
            &mut shown.replacement,
            window,
            cx,
            |state| state.placeholder("$1, ${user}…"),
            |app| &mut app.fields,
        );
        let p = pal();
        let font = ui::code_font(cx);
        let flag = |id: &'static str, label: &'static str, on: bool, set: fn(&mut Flags, bool)| {
            checkbox(id, label, on, cx.listener(move |this, checked: &bool, _, cx| {
                if let Some(shown) = &mut this.power.regex {
                    set(&mut shown.flags, *checked);
                }
                cx.notify();
            }))
        };
        let flags = shown.flags;
        let found = regex_lab::run(&shown.pattern, flags, &shown.text);
        let count = match &found {
            Ok(found) => {
                let count = if found.len() >= regex_lab::MAX_FOUND {
                    format!("{}+ matches", regex_lab::MAX_FOUND)
                } else if found.len() == 1 {
                    "1 match".to_owned()
                } else {
                    format!("{} matches", found.len())
                };
                div().font_weight(FontWeight::SEMIBOLD).child(count)
            }
            Err(err) => error(err.lines().last().unwrap_or(err).to_owned()),
        };
        // The text with its matches marked, as it is typed.
        let mark = HighlightStyle {
            background_color: Some(ui::alpha(p.accent, 0.35)),
            ..HighlightStyle::default()
        };
        let mut at = 0;
        let marks: Vec<_> = found
            .as_ref()
            .map(|found| {
                found
                    .iter()
                    .map(|found| found.range.clone())
                    .filter(|range| {
                        let text = &shown.text;
                        let fits = range.start >= at
                            && range.end <= text.len()
                            && text.is_char_boundary(range.start)
                            && text.is_char_boundary(range.end);
                        if fits {
                            at = range.end;
                        }
                        fits && !range.is_empty()
                    })
                    .map(|range| (range, mark))
                    .collect()
            })
            .unwrap_or_default();
        let marked = StyledText::new(shown.text.clone()).with_highlights(marks);
        let mut body = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().font_family(font.clone()).child(ui::input(&pattern)))
            .child(
                div()
                    .flex()
                    .gap_4()
                    .child(flag("regex-case", "Ignore case", flags.ignore_case, |flags, on| flags.ignore_case = on))
                    .child(flag("regex-lines", "^ $ per line", flags.multi_line, |flags, on| flags.multi_line = on))
                    .child(flag("regex-dot", ". matches line breaks", flags.dot_all, |flags, on| flags.dot_all = on)),
            )
            .child(count)
            .child(ui::heading("TEXT"))
            .child(ui::textarea(&text).h(px(120.0)).font_family(font.clone()))
            .child(
                div()
                    .id("regex-marked")
                    .max_h(px(140.0))
                    .overflow_y_scroll()
                    .p_2()
                    .rounded(px(6.0))
                    .bg(p.surface)
                    .font_family(font.clone())
                    .child(marked),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(ui::dim("Replace with"))
                    .child(div().flex_1().font_family(font.clone()).child(ui::input(&replacement))),
            );
        if !shown.replacement.is_empty()
            && let Ok(replaced) = regex_lab::replace(&shown.pattern, flags, &shown.text, &shown.replacement)
        {
            body = body.child(code(replaced, cx));
        }
        if let Ok(found) = &found
            && !found.is_empty()
        {
            let rows = found
                .iter()
                .enumerate()
                .take(200)
                .map(|(index, found)| {
                    let groups: Vec<String> = found
                        .groups
                        .iter()
                        .map(|group| format!("{} = {}", group.name, group.text))
                        .collect();
                    vec![
                        ui::dim((index + 1).to_string()).into_any_element(),
                        code(found.text.clone(), cx)
                            .font_weight(FontWeight::SEMIBOLD)
                            .into_any_element(),
                        code(groups.join("   "), cx).into_any_element(),
                    ]
                })
                .collect();
            body = body.child(ui::heading("MATCHES")).child(
                div()
                    .id("regex-found")
                    .max_h(px(200.0))
                    .overflow_y_scroll()
                    .child(grid(3, None, rows)),
            );
        }
        let frame = Frame::new("regex-window", "Regex lab", 760.0, 640.0).glyph(icon::ASTERISK);
        Some(self.floating(frame, body, |app| app.power.regex = None, window, cx))
    }
}

fn tooltip(text: String) -> impl Fn(&mut Window, &mut App) -> gpui_kit::AnyView {
    let text = SharedString::from(text);
    move |window, cx| gpui_kit::component::tooltip::Tooltip::new(text.clone()).build(window, cx)
}

/// What `tool` makes of `input`: encoded or decoded, read, hashed.
fn tool_result(tool: Tool, forward: bool, input: &str) -> Result<String, String> {
    match tool {
        Tool::Base64 if forward => Ok(toolbox::base64_encode(input.as_bytes())),
        Tool::Base64 => {
            toolbox::base64_decode(input).map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        }
        Tool::Url if forward => Ok(toolbox::url_encode(input)),
        Tool::Url => toolbox::url_decode(input),
        Tool::Json if forward => toolbox::json_pretty(input),
        Tool::Json => toolbox::json_minify(input),
        Tool::Time => {
            let text = input.trim();
            match text.parse::<i64>() {
                Ok(stamp) => Ok(toolbox::timestamp_to_date(stamp)),
                Err(_) => toolbox::date_to_timestamp(text).map(|stamp| stamp.to_string()),
            }
        }
        Tool::Hash => Ok(toolbox::hashes(input)
            .into_iter()
            .map(|(name, hash)| format!("{name:<8} {hash}"))
            .collect::<Vec<_>>()
            .join("\n")),
        Tool::Jwt => toolbox::jwt_decode(input).map(|jwt| {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |time| time.as_secs() as i64);
            let mut text = String::new();
            if let Some(expires) = jwt.expires {
                let state = if expires < now { "EXPIRED" } else { "valid until" };
                text.push_str(&format!("{state} {}\n", toolbox::timestamp_to_date(expires)));
            }
            if let Some(issued) = jwt.issued {
                text.push_str(&format!("issued {}\n", toolbox::timestamp_to_date(issued)));
            }
            format!(
                "{text}\nHEADER\n{}\n\nPAYLOAD\n{}\n\n(the signature is not checked)",
                jwt.header, jwt.payload
            )
        }),
        Tool::Uuid => Ok(String::new()),
    }
}

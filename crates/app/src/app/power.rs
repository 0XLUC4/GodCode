//! Developer toolbox, regex lab, coding time and the memory GodCode uses: the small tools
//! people otherwise look for on websites or in extensions.

use godcode_core::activity::{self, Activity};
use godcode_core::regex_lab::{self, Flags};
use godcode_core::toolbox;

use super::*;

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

}

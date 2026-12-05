//! What the logic of the app asks of its toolkit, kept apart from GPUI: colours, points and
//! keys, and a context through which it asks for a repaint, the clipboard or the window.
//!
//! The window (`app::view`) fills the context with what happened since the last frame (keys,
//! clicks, the time) and carries out what the logic asked of it once the frame is done.
//! The names follow those the logic was first written against, so it reads as it did.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

// ------------------------------------------------------------------------- colours

/// A colour, its channels not multiplied by its opacity.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Color32 {
    r: u8,
    g: u8,
    b: u8,
    a: u8,
}

impl Color32 {
    pub const TRANSPARENT: Self = Self::from_rgba_unmultiplied(0, 0, 0, 0);
    pub const BLACK: Self = Self::from_rgb(0, 0, 0);
    pub const WHITE: Self = Self::from_rgb(255, 255, 255);

    pub const fn from_rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    pub const fn from_rgba_unmultiplied(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    /// A colour whose channels were multiplied by its opacity.
    pub const fn from_rgba_premultiplied(r: u8, g: u8, b: u8, a: u8) -> Self {
        if a == 0 {
            return Self::TRANSPARENT;
        }
        Self {
            r: unmultiply(r, a),
            g: unmultiply(g, a),
            b: unmultiply(b, a),
            a,
        }
    }

    pub const fn from_black_alpha(a: u8) -> Self {
        Self::from_rgba_unmultiplied(0, 0, 0, a)
    }

    pub const fn r(self) -> u8 {
        self.r
    }

    pub const fn g(self) -> u8 {
        self.g
    }

    pub const fn b(self) -> u8 {
        self.b
    }

    pub const fn a(self) -> u8 {
        self.a
    }

    /// The colour with its opacity scaled by `factor`.
    pub fn gamma_multiply(self, factor: f32) -> Self {
        let a = (f32::from(self.a) * factor.clamp(0.0, 1.0)).round() as u8;
        Self { a, ..self }
    }

    pub fn linear_multiply(self, factor: f32) -> Self {
        self.gamma_multiply(factor)
    }

    /// Red, green, blue and opacity, the channels multiplied by the opacity.
    pub fn to_array(self) -> [u8; 4] {
        let times = |channel: u8| (u32::from(channel) * u32::from(self.a) / 255) as u8;
        [times(self.r), times(self.g), times(self.b), self.a]
    }

    pub fn to_srgba_unmultiplied(self) -> [u8; 4] {
        [self.r, self.g, self.b, self.a]
    }
}

/// A channel multiplied by the opacity `a`, back as it was.
const fn unmultiply(channel: u8, a: u8) -> u8 {
    // Rounded: 0x40 at half opacity reads back as 0x80, not 0x7F.
    let value = (channel as u32 * 255 + a as u32 / 2) / a as u32;
    if value > 255 { 255 } else { value as u8 }
}

impl From<Color32> for gpui_kit::Rgba {
    fn from(color: Color32) -> Self {
        Self {
            r: f32::from(color.r) / 255.0,
            g: f32::from(color.g) / 255.0,
            b: f32::from(color.b) / 255.0,
            a: f32::from(color.a) / 255.0,
        }
    }
}

impl From<Color32> for gpui_kit::Hsla {
    fn from(color: Color32) -> Self {
        gpui_kit::Rgba::from(color).into()
    }
}

// ------------------------------------------------------------------- points, areas

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pos2 {
    pub x: f32,
    pub y: f32,
}

pub const fn vec2(x: f32, y: f32) -> Vec2 {
    Vec2 { x, y }
}

pub const fn pos2(x: f32, y: f32) -> Pos2 {
    Pos2 { x, y }
}

impl Vec2 {
    pub const ZERO: Self = vec2(0.0, 0.0);

    pub fn splat(value: f32) -> Self {
        vec2(value, value)
    }

    pub fn length(self) -> f32 {
        self.x.hypot(self.y)
    }
}

impl Pos2 {
    pub const ZERO: Self = pos2(0.0, 0.0);

    pub fn to_vec2(self) -> Vec2 {
        vec2(self.x, self.y)
    }

    pub fn distance(self, other: Self) -> f32 {
        (self - other).length()
    }
}

impl std::ops::Add<Vec2> for Pos2 {
    type Output = Pos2;
    fn add(self, by: Vec2) -> Pos2 {
        pos2(self.x + by.x, self.y + by.y)
    }
}

impl std::ops::Sub<Vec2> for Pos2 {
    type Output = Pos2;
    fn sub(self, by: Vec2) -> Pos2 {
        pos2(self.x - by.x, self.y - by.y)
    }
}

impl std::ops::Sub for Pos2 {
    type Output = Vec2;
    fn sub(self, other: Pos2) -> Vec2 {
        vec2(self.x - other.x, self.y - other.y)
    }
}

impl std::ops::Add for Vec2 {
    type Output = Vec2;
    fn add(self, other: Vec2) -> Vec2 {
        vec2(self.x + other.x, self.y + other.y)
    }
}

impl std::ops::Sub for Vec2 {
    type Output = Vec2;
    fn sub(self, other: Vec2) -> Vec2 {
        vec2(self.x - other.x, self.y - other.y)
    }
}

impl std::ops::Mul<f32> for Vec2 {
    type Output = Vec2;
    fn mul(self, by: f32) -> Vec2 {
        vec2(self.x * by, self.y * by)
    }
}

/// An area of the window, in logical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub min: Pos2,
    pub max: Pos2,
}

impl Rect {
    pub const ZERO: Self = Self {
        min: Pos2::ZERO,
        max: Pos2::ZERO,
    };

    pub fn from_min_max(min: Pos2, max: Pos2) -> Self {
        Self { min, max }
    }

    pub fn from_min_size(min: Pos2, size: Vec2) -> Self {
        Self {
            min,
            max: min + size,
        }
    }

    pub fn width(&self) -> f32 {
        self.max.x - self.min.x
    }

    pub fn height(&self) -> f32 {
        self.max.y - self.min.y
    }

    pub fn size(&self) -> Vec2 {
        self.max - self.min
    }

    pub fn left(&self) -> f32 {
        self.min.x
    }

    pub fn right(&self) -> f32 {
        self.max.x
    }

    pub fn top(&self) -> f32 {
        self.min.y
    }

    pub fn bottom(&self) -> f32 {
        self.max.y
    }

    pub fn center(&self) -> Pos2 {
        pos2(
            (self.min.x + self.max.x) / 2.0,
            (self.min.y + self.max.y) / 2.0,
        )
    }

    pub fn contains(&self, at: Pos2) -> bool {
        (self.min.x..=self.max.x).contains(&at.x) && (self.min.y..=self.max.y).contains(&at.y)
    }

    pub fn translate(self, by: Vec2) -> Self {
        Self {
            min: self.min + by,
            max: self.max + by,
        }
    }

    pub fn expand2(self, by: Vec2) -> Self {
        Self {
            min: self.min - by,
            max: self.max + by,
        }
    }

    pub fn expand(self, by: f32) -> Self {
        self.expand2(Vec2::splat(by))
    }

    pub fn intersects(&self, other: Rect) -> bool {
        self.min.x <= other.max.x
            && other.min.x <= self.max.x
            && self.min.y <= other.max.y
            && other.min.y <= self.max.y
    }
}

impl From<gpui_kit::Bounds<gpui_kit::Pixels>> for Rect {
    fn from(bounds: gpui_kit::Bounds<gpui_kit::Pixels>) -> Self {
        let min = pos2(f32::from(bounds.origin.x), f32::from(bounds.origin.y));
        Rect::from_min_size(
            min,
            vec2(f32::from(bounds.size.width), f32::from(bounds.size.height)),
        )
    }
}

// --------------------------------------------------------------------------- keys

/// A key of the keyboard, by what it is rather than where it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    ArrowDown,
    ArrowLeft,
    ArrowRight,
    ArrowUp,
    Escape,
    Tab,
    Backspace,
    Enter,
    Space,
    Insert,
    Delete,
    Home,
    End,
    PageUp,
    PageDown,
    Backslash,
    Backtick,
    Colon,
    Comma,
    Equals,
    Minus,
    Period,
    Plus,
    Semicolon,
    Slash,
    Num0,
    Num1,
    Num2,
    Num3,
    Num4,
    Num5,
    Num6,
    Num7,
    Num8,
    Num9,
    A,
    B,
    C,
    D,
    E,
    F,
    G,
    H,
    I,
    J,
    K,
    L,
    M,
    N,
    O,
    P,
    Q,
    R,
    S,
    T,
    U,
    V,
    W,
    X,
    Y,
    Z,
    F1,
    F2,
    F3,
    F4,
    F5,
    F6,
    F7,
    F8,
    F9,
    F10,
    F11,
    F12,
}

/// Every key with the name it is written with, as in a file of shortcuts.
const KEY_NAMES: &[(Key, &str)] = &[
    (Key::ArrowDown, "Down"),
    (Key::ArrowLeft, "Left"),
    (Key::ArrowRight, "Right"),
    (Key::ArrowUp, "Up"),
    (Key::Escape, "Escape"),
    (Key::Tab, "Tab"),
    (Key::Backspace, "Backspace"),
    (Key::Enter, "Enter"),
    (Key::Space, "Space"),
    (Key::Insert, "Insert"),
    (Key::Delete, "Delete"),
    (Key::Home, "Home"),
    (Key::End, "End"),
    (Key::PageUp, "PageUp"),
    (Key::PageDown, "PageDown"),
    (Key::Backslash, "\\"),
    (Key::Backtick, "`"),
    (Key::Colon, ":"),
    (Key::Comma, ","),
    (Key::Equals, "="),
    (Key::Minus, "-"),
    (Key::Period, "."),
    (Key::Plus, "+"),
    (Key::Semicolon, ";"),
    (Key::Slash, "/"),
    (Key::Num0, "0"),
    (Key::Num1, "1"),
    (Key::Num2, "2"),
    (Key::Num3, "3"),
    (Key::Num4, "4"),
    (Key::Num5, "5"),
    (Key::Num6, "6"),
    (Key::Num7, "7"),
    (Key::Num8, "8"),
    (Key::Num9, "9"),
    (Key::A, "A"),
    (Key::B, "B"),
    (Key::C, "C"),
    (Key::D, "D"),
    (Key::E, "E"),
    (Key::F, "F"),
    (Key::G, "G"),
    (Key::H, "H"),
    (Key::I, "I"),
    (Key::J, "J"),
    (Key::K, "K"),
    (Key::L, "L"),
    (Key::M, "M"),
    (Key::N, "N"),
    (Key::O, "O"),
    (Key::P, "P"),
    (Key::Q, "Q"),
    (Key::R, "R"),
    (Key::S, "S"),
    (Key::T, "T"),
    (Key::U, "U"),
    (Key::V, "V"),
    (Key::W, "W"),
    (Key::X, "X"),
    (Key::Y, "Y"),
    (Key::Z, "Z"),
    (Key::F1, "F1"),
    (Key::F2, "F2"),
    (Key::F3, "F3"),
    (Key::F4, "F4"),
    (Key::F5, "F5"),
    (Key::F6, "F6"),
    (Key::F7, "F7"),
    (Key::F8, "F8"),
    (Key::F9, "F9"),
    (Key::F10, "F10"),
    (Key::F11, "F11"),
    (Key::F12, "F12"),
];

impl Key {
    pub fn name(self) -> &'static str {
        KEY_NAMES
            .iter()
            .find(|(key, _)| *key == self)
            .map_or("", |(_, name)| name)
    }

    /// The key written `name`, whatever its case; the arrows also as `ArrowUp`…
    pub fn from_name(name: &str) -> Option<Self> {
        let name = name.strip_prefix("Arrow").unwrap_or(name);
        let alias = match name.to_ascii_lowercase().as_str() {
            "esc" => "Escape",
            "return" => "Enter",
            "del" => "Delete",
            "pgup" => "PageUp",
            "pgdn" | "pagedown" => "PageDown",
            "pageup" => "PageUp",
            "backtick" | "grave" => "`",
            "backslash" => "\\",
            "slash" => "/",
            "minus" => "-",
            "plus" => "+",
            "equals" => "=",
            "colon" => ":",
            _ => name,
        };
        KEY_NAMES
            .iter()
            .find(|(_, known)| known.eq_ignore_ascii_case(alias))
            .map(|(key, _)| *key)
    }

    /// The key a keystroke of GPUI names (`"a"`, `"enter"`, `"f5"`, `"\\"`…).
    pub fn from_gpui(name: &str) -> Option<Self> {
        Some(match name {
            "up" => Key::ArrowUp,
            "down" => Key::ArrowDown,
            "left" => Key::ArrowLeft,
            "right" => Key::ArrowRight,
            "escape" => Key::Escape,
            "tab" => Key::Tab,
            "backspace" => Key::Backspace,
            "enter" => Key::Enter,
            "space" => Key::Space,
            "insert" => Key::Insert,
            "delete" => Key::Delete,
            "home" => Key::Home,
            "end" => Key::End,
            "pageup" => Key::PageUp,
            "pagedown" => Key::PageDown,
            other => return Key::from_name(other),
        })
    }
}

/// The keys held with another.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Modifiers {
    pub alt: bool,
    pub ctrl: bool,
    pub shift: bool,
    /// The Command key of a Mac.
    pub mac_cmd: bool,
    /// Ctrl, or Command on a Mac: the key of the shortcuts.
    pub command: bool,
}

impl Modifiers {
    pub const NONE: Self = Self {
        alt: false,
        ctrl: false,
        shift: false,
        mac_cmd: false,
        command: false,
    };
    pub const ALT: Self = Self {
        alt: true,
        ..Self::NONE
    };
    pub const CTRL: Self = Self {
        ctrl: true,
        ..Self::NONE
    };
    pub const SHIFT: Self = Self {
        shift: true,
        ..Self::NONE
    };
    pub const COMMAND: Self = Self {
        ctrl: !cfg!(target_os = "macos"),
        mac_cmd: cfg!(target_os = "macos"),
        command: true,
        ..Self::NONE
    };

    pub fn is_none(&self) -> bool {
        !self.alt && !self.ctrl && !self.shift && !self.mac_cmd && !self.command
    }

    pub fn any(&self) -> bool {
        !self.is_none()
    }

    pub fn shift_only(&self) -> bool {
        self.shift && !(self.alt || self.command || self.ctrl || self.mac_cmd)
    }

    pub fn command_only(&self) -> bool {
        !self.alt && !self.shift && self.command
    }

    /// The keys held are exactly `wanted`.
    pub fn matches_exact(&self, wanted: Modifiers) -> bool {
        self.alt == wanted.alt && self.shift == wanted.shift && self.command == wanted.command
    }

    pub fn from_gpui(modifiers: &gpui_kit::Modifiers) -> Self {
        let command = if cfg!(target_os = "macos") {
            modifiers.platform
        } else {
            modifiers.control
        };
        Self {
            alt: modifiers.alt,
            ctrl: modifiers.control,
            shift: modifiers.shift,
            mac_cmd: cfg!(target_os = "macos") && modifiers.platform,
            command,
        }
    }
}

impl std::ops::BitOrAssign for Modifiers {
    fn bitor_assign(&mut self, other: Self) {
        *self = *self | other;
    }
}

impl std::ops::BitOr for Modifiers {
    type Output = Self;
    fn bitor(self, other: Self) -> Self {
        Self {
            alt: self.alt || other.alt,
            ctrl: self.ctrl || other.ctrl,
            shift: self.shift || other.shift,
            mac_cmd: self.mac_cmd || other.mac_cmd,
            command: self.command || other.command,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyboardShortcut {
    pub modifiers: Modifiers,
    pub logical_key: Key,
}

impl KeyboardShortcut {
    pub const fn new(modifiers: Modifiers, logical_key: Key) -> Self {
        Self {
            modifiers,
            logical_key,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerButton {
    Primary,
    Secondary,
    Middle,
}

/// Something the user did, as the window tells it.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Key {
        key: Key,
        pressed: bool,
        repeat: bool,
        modifiers: Modifiers,
    },
    /// What a key typed.
    Text(String),
    Copy,
    Cut,
    Paste(String),
    PointerMoved(Pos2),
    PointerButton {
        pos: Pos2,
        button: PointerButton,
        pressed: bool,
        modifiers: Modifiers,
    },
    MouseWheel {
        delta: Vec2,
        modifiers: Modifiers,
    },
}

/// The pointer, as of this frame.
#[derive(Clone, Debug, Default)]
pub struct PointerState {
    pub pos: Option<Pos2>,
    pub primary: bool,
    pub secondary: bool,
    pub pressed: bool,
    pub released: bool,
    pub press_origin: Option<Pos2>,
}

impl PointerState {
    pub fn any_pressed(&self) -> bool {
        self.pressed
    }

    pub fn primary_pressed(&self) -> bool {
        self.pressed && self.primary
    }

    pub fn primary_down(&self) -> bool {
        self.primary
    }

    pub fn hover_pos(&self) -> Option<Pos2> {
        self.pos
    }

    pub fn interact_pos(&self) -> Option<Pos2> {
        self.pos
    }

    pub fn press_origin(&self) -> Option<Pos2> {
        self.press_origin
    }

    pub fn button_pressed(&self, button: PointerButton) -> bool {
        self.pressed && self.is_down(button)
    }

    pub fn button_released(&self, _button: PointerButton) -> bool {
        self.released
    }

    fn is_down(&self, button: PointerButton) -> bool {
        match button {
            PointerButton::Primary => self.primary,
            PointerButton::Secondary => self.secondary,
            PointerButton::Middle => false,
        }
    }
}

/// The state of the window: whether it is asked to close.
#[derive(Clone, Debug, Default)]
pub struct ViewportInfo {
    close_requested: bool,
}

impl ViewportInfo {
    pub fn close_requested(&self) -> bool {
        self.close_requested
    }
}

/// What happened since the last frame.
#[derive(Clone, Debug, Default)]
pub struct InputState {
    /// Seconds since the app started.
    pub time: f64,
    pub modifiers: Modifiers,
    /// The window has the keyboard.
    pub focused: bool,
    pub events: Vec<Event>,
    pub pointer: PointerState,
    pub smooth_scroll_delta: Vec2,
    pub raw: RawInput,
    viewport: ViewportInfo,
}

/// What the window was given from outside: files dropped on it.
#[derive(Clone, Debug, Default)]
pub struct RawInput {
    pub dropped_files: Vec<DroppedFile>,
}

#[derive(Clone, Debug, Default)]
pub struct DroppedFile {
    pub path: Option<std::path::PathBuf>,
}

impl InputState {
    pub fn key_pressed(&self, wanted: Key) -> bool {
        self.events.iter().any(|event| {
            matches!(event, Event::Key { key, pressed: true, .. } if *key == wanted)
        })
    }

    /// Take a press of `key` with exactly `modifiers` held, if there is one.
    pub fn consume_key(&mut self, modifiers: Modifiers, key: Key) -> bool {
        let found = self.events.iter().position(|event| {
            matches!(event, Event::Key { key: pressed, pressed: true, modifiers: held, .. }
                if *pressed == key && held.matches_exact(modifiers))
        });
        found.map(|index| self.events.remove(index)).is_some()
    }

    pub fn consume_shortcut(&mut self, shortcut: &KeyboardShortcut) -> bool {
        self.consume_key(shortcut.modifiers, shortcut.logical_key)
    }

    pub fn viewport(&self) -> &ViewportInfo {
        &self.viewport
    }

    pub fn zoom_delta(&self) -> f32 {
        1.0
    }
}

/// What the logic asks the window to do.
#[derive(Clone, Debug, PartialEq)]
pub enum ViewportCommand {
    Title(String),
    Close,
    /// Keep the window open: the close asked for waits for the user.
    CancelClose,
    Focus,
    RequestCut,
    RequestCopy,
    RequestPaste,
    /// Draw the code with the font of these bytes; the built-in one with none.
    CodeFont(Option<Vec<u8>>),
}

/// Something the logic names to keep its state under: an editor, a field.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Id(u64);

impl Id {
    pub fn new(source: impl Hash) -> Self {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        source.hash(&mut hasher);
        Self(hasher.finish())
    }

    pub fn with(self, child: impl Hash) -> Self {
        Self::new((self.0, child))
    }

    pub fn value(self) -> u64 {
        self.0
    }
}

/// What the logic last asked about focus.
#[derive(Default)]
pub struct Memory {
    focused: Option<Id>,
    /// Give the keyboard to this one at the next frame.
    pub wanted: Option<Id>,
}

impl Memory {
    pub fn has_focus(&self, id: Id) -> bool {
        self.focused == Some(id)
    }

    pub fn focused(&self) -> Option<Id> {
        self.focused
    }

    pub fn request_focus(&mut self, id: Id) {
        self.wanted = Some(id);
    }

    pub fn surrender_focus(&mut self, id: Id) {
        if self.focused == Some(id) {
            self.focused = None;
        }
    }
}

/// Values kept by id from one frame to the next.
#[derive(Default)]
pub struct Data {
    values: HashMap<(Id, std::any::TypeId), Box<dyn std::any::Any + Send>>,
}

impl Data {
    pub fn get_temp<T: Clone + 'static>(&self, id: Id) -> Option<T> {
        let key = (id, std::any::TypeId::of::<T>());
        self.values.get(&key)?.downcast_ref::<T>().cloned()
    }

    pub fn insert_temp<T: Send + 'static>(&mut self, id: Id, value: T) {
        let key = (id, std::any::TypeId::of::<T>());
        self.values.insert(key, Box::new(value));
    }

    pub fn remove<T: 'static>(&mut self, id: Id) {
        self.values.remove(&(id, std::any::TypeId::of::<T>()));
    }
}

#[derive(Default)]
struct Shared {
    input: InputState,
    memory: Memory,
    data: Data,
    commands: Vec<ViewportCommand>,
    copied: Option<String>,
    /// Draw again as soon as possible, or by then.
    repaint: Option<Instant>,
    pixels_per_point: f32,
}

/// The context the logic of the app works through. Cheap to clone: the clones share it,
/// and threads hold one to ask for a repaint once they found something.
#[derive(Clone)]
pub struct Context {
    shared: Arc<Mutex<Shared>>,
    started: Instant,
}

impl Default for Context {
    fn default() -> Self {
        Self {
            shared: Arc::new(Mutex::new(Shared {
                pixels_per_point: 1.0,
                ..Default::default()
            })),
            started: Instant::now(),
        }
    }
}

impl Context {
    fn lock(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn input<R>(&self, read: impl FnOnce(&InputState) -> R) -> R {
        read(&self.lock().input)
    }

    pub fn input_mut<R>(&self, change: impl FnOnce(&mut InputState) -> R) -> R {
        change(&mut self.lock().input)
    }

    pub fn memory<R>(&self, read: impl FnOnce(&Memory) -> R) -> R {
        read(&self.lock().memory)
    }

    pub fn memory_mut<R>(&self, change: impl FnOnce(&mut Memory) -> R) -> R {
        change(&mut self.lock().memory)
    }

    pub fn data<R>(&self, read: impl FnOnce(&Data) -> R) -> R {
        read(&self.lock().data)
    }

    pub fn data_mut<R>(&self, change: impl FnOnce(&mut Data) -> R) -> R {
        change(&mut self.lock().data)
    }

    pub fn request_repaint(&self) {
        self.lock().repaint = Some(Instant::now());
    }

    pub fn request_repaint_after(&self, after: Duration) {
        let at = Instant::now() + after;
        let mut shared = self.lock();
        shared.repaint = Some(shared.repaint.map_or(at, |before| before.min(at)));
    }

    pub fn copy_text(&self, text: String) {
        self.lock().copied = Some(text);
    }

    pub fn send_viewport_cmd(&self, command: ViewportCommand) {
        self.lock().commands.push(command);
    }

    pub fn pixels_per_point(&self) -> f32 {
        self.lock().pixels_per_point
    }

    /// Seconds since the app started.
    pub fn now(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }

    // ---------------------------------------------------------- for the window only

    /// Start a frame: the time, the keys held, whether the window has the keyboard.
    pub fn begin(&self, modifiers: Modifiers, focused: bool, pixels_per_point: f32) {
        let time = self.now();
        let mut shared = self.lock();
        shared.input.time = time;
        shared.input.modifiers = modifiers;
        shared.input.focused = focused;
        shared.pixels_per_point = pixels_per_point;
    }

    /// End a frame: what happened was seen.
    pub fn end(&self) {
        let mut shared = self.lock();
        let input = &mut shared.input;
        input.events.clear();
        input.raw.dropped_files.clear();
        input.pointer.pressed = false;
        input.pointer.released = false;
        input.smooth_scroll_delta = Vec2::ZERO;
        input.viewport.close_requested = false;
    }

    pub fn push_event(&self, event: Event) {
        self.lock().input.events.push(event);
    }

    /// Whether `event` is still waiting, nobody having taken it.
    pub fn has_event(&self, event: &Event) -> bool {
        self.lock().input.events.contains(event)
    }

    pub fn drop_files(&self, paths: Vec<std::path::PathBuf>) {
        let files = paths.into_iter().map(|path| DroppedFile { path: Some(path) });
        let mut shared = self.lock();
        shared.input.raw.dropped_files.extend(files);
    }

    pub fn ask_close(&self) {
        self.lock().input.viewport.close_requested = true;
    }

    pub fn pointer_mut<R>(&self, change: impl FnOnce(&mut PointerState) -> R) -> R {
        change(&mut self.lock().input.pointer)
    }

    pub fn set_focused(&self, id: Option<Id>) {
        self.lock().memory.focused = id;
    }

    pub fn take_commands(&self) -> Vec<ViewportCommand> {
        std::mem::take(&mut self.lock().commands)
    }

    pub fn take_copied(&self) -> Option<String> {
        self.lock().copied.take()
    }

    /// When to draw again, if anything asked for it.
    pub fn take_repaint(&self) -> Option<Instant> {
        self.lock().repaint.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shortcut_is_taken_once_and_only_with_its_keys() {
        let ctx = Context::default();
        let press = |modifiers| Event::Key {
            key: Key::S,
            pressed: true,
            repeat: false,
            modifiers,
        };
        ctx.push_event(press(Modifiers::COMMAND | Modifiers::SHIFT));
        let plain = KeyboardShortcut::new(Modifiers::COMMAND, Key::S);
        assert!(!ctx.input_mut(|input| input.consume_shortcut(&plain)));
        let shifted = KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::S);
        assert!(ctx.input_mut(|input| input.consume_shortcut(&shifted)));
        assert!(!ctx.input_mut(|input| input.consume_shortcut(&shifted)));
    }

    #[test]
    fn keys_are_read_by_their_names() {
        assert_eq!(Key::from_name("ArrowUp"), Some(Key::ArrowUp));
        assert_eq!(Key::from_name("f5"), Some(Key::F5));
        assert_eq!(Key::from_gpui("enter"), Some(Key::Enter));
        assert_eq!(Key::from_gpui("\\"), Some(Key::Backslash));
        assert_eq!(Key::from_name("nothing"), None);
    }

    #[test]
    fn a_premultiplied_colour_is_read_back() {
        let color = Color32::from_rgba_premultiplied(0x40, 0x20, 0x00, 0x80);
        assert_eq!(color.to_srgba_unmultiplied(), [0x80, 0x40, 0x00, 0x80]);
    }
}

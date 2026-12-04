//! Transient notifications, bottom-right.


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

}

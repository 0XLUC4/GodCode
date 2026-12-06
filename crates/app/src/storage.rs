//! Where CodeEditor keeps its settings: a folder of the user, and in it the values of the app
//! by name (`settings.json`).
//!
//! The folder is the one the first versions used, so nothing set there is lost; their
//! values, written in `app.ron`, are read once when `settings.json` is not there yet.

use std::collections::BTreeMap;
use std::path::PathBuf;

/// The folder of the settings, made if missing.
pub fn dir() -> Option<PathBuf> {
    let dir = base()?;
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

#[cfg(windows)]
fn base() -> Option<PathBuf> {
    let roaming = std::env::var_os("APPDATA")?;
    Some(PathBuf::from(roaming).join(crate::APP_NAME).join("data"))
}

#[cfg(target_os = "macos")]
fn base() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(
        PathBuf::from(home)
            .join("Library/Application Support")
            .join(crate::APP_NAME),
    )
}

#[cfg(all(unix, not(target_os = "macos")))]
fn base() -> Option<PathBuf> {
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/share")))?;
    Some(data.join(crate::APP_NAME.to_lowercase()))
}

/// The values of the app by name.
#[derive(Default)]
pub struct Storage {
    values: BTreeMap<String, String>,
}

impl Storage {
    pub fn load() -> Self {
        let Some(dir) = dir() else {
            return Self::default();
        };
        let read = |name: &str| std::fs::read_to_string(dir.join(name)).ok();
        let values = read("settings.json")
            .and_then(|text| serde_json::from_str(&text).ok())
            .or_else(|| read("app.ron").and_then(|text| parse_ron(&text)))
            .unwrap_or_default();
        Self { values }
    }

    pub fn get_string(&self, key: &str) -> Option<String> {
        self.values.get(key).cloned()
    }

    pub fn set_string(&mut self, key: &str, value: String) {
        self.values.insert(key.to_owned(), value);
    }

    /// Write the values down. Through a temporary file: a failure leaves the last ones.
    pub fn flush(&self) -> Result<(), String> {
        let dir = dir().ok_or("No folder to keep the settings in")?;
        let text = serde_json::to_string_pretty(&self.values).map_err(|err| err.to_string())?;
        crate::platform::write_atomic(&dir.join("settings.json"), text.as_bytes())
    }
}

/// The map of strings `app.ron` holds. RON writes it as JSON does, but for the comma it
/// leaves after the last value.
fn parse_ron(text: &str) -> Option<BTreeMap<String, String>> {
    let trimmed = text.trim_end();
    let body = trimmed.strip_suffix('}')?.trim_end();
    let body = body.strip_suffix(',').unwrap_or(body);
    serde_json::from_str(&format!("{body}\n}}")).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_settings_of_the_first_versions_are_read() {
        let ron = "{\n    \"dark_mode\": \"1\",\n    \"recent\": \"C:\\\\a\\nC:\\\\b\",\n}";
        let values = parse_ron(ron).expect("a map of strings");
        assert_eq!(values["dark_mode"], "1");
        assert_eq!(values["recent"], "C:\\a\nC:\\b");
        assert_eq!(parse_ron("{}").map(|values| values.len()), Some(0));
        assert!(parse_ron("not ron").is_none());
    }
}

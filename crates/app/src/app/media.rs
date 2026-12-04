//! Pictures, videos and sounds open in a tab of their own: a picture is drawn, a video or
//! a sound plays in the web view of the system.

use super::*;

/// What a tab shows in place of a text.
pub(super) enum Media {
    /// The picture, decoded for GPUI; its size in pixels; the zoom, `None` to fit the view.
    Picture {
        image: std::sync::Arc<gpui_kit::RenderImage>,
        size: [usize; 2],
        zoom: Option<f32>,
    },
    /// Played by the web view.
    Player,
}

#[derive(Debug, PartialEq)]
enum Kind {
    Picture,
    Player,
}

fn kind_of(path: &Path) -> Option<Kind> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    match extension.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" => Some(Kind::Picture),
        "mp4" | "webm" | "mov" | "m4v" | "ogv" | "mp3" | "wav" | "ogg" | "oga" | "m4a" | "flac"
        | "aac" | "opus" => Some(Kind::Player),
        _ => None,
    }
}

/// `path` as a `file:` address.
fn file_url(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    let mut url = String::from("file:///");
    for byte in text.trim_start_matches('/').bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b':' | b'-' | b'_' | b'.' | b'~' => {
                url.push(byte as char);
            }
            _ => url.push_str(&format!("%{byte:02X}")),
        }
    }
    url
}

/// A size in bytes as people read it.
fn size_text(bytes: u64) -> String {
    match bytes {
        0..1_000 => format!("{bytes} B"),
        1_000..1_000_000 => format!("{:.0} KB", bytes as f64 / 1e3),
        1_000_000..1_000_000_000 => format!("{:.1} MB", bytes as f64 / 1e6),
        _ => format!("{:.2} GB", bytes as f64 / 1e9),
    }
}

/// The picture of the file at `path`, decoded.
fn picture(path: &Path) -> Result<Media, String> {
    let decoded = image::open(path).map_err(|err| err.to_string())?;
    let mut pixels = decoded.to_rgba8();
    let size = [pixels.width() as usize, pixels.height() as usize];
    // GPUI draws pictures as BGRA.
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    let frame = image::Frame::new(pixels);
    let image = gpui_kit::RenderImage::new(vec![frame]);
    Ok(Media::Picture {
        image: std::sync::Arc::new(image),
        size,
        zoom: None,
    })
}

impl GodApp {
    /// Open `path` in a tab when it is a picture, a video or a sound: whether it opened;
    /// `None` when it is none of them.
    pub(super) fn open_media(&mut self, ctx: &Context, path: &Path) -> Option<bool> {
        let kind = kind_of(path)?;
        let name = file_name(path);
        let media = match kind {
            Kind::Picture => match picture(path) {
                Ok(media) => media,
                Err(err) => {
                    self.toasts.error(format!("Cannot open {name}: {err}"));
                    return Some(false);
                }
            },
            Kind::Player => Media::Player,
        };
        if !self.folder().is_some_and(|root| path.starts_with(root)) {
            self.remember(path);
        }
        let empty = Decoded {
            text: String::new(),
            ending: LineEnding::Lf,
            bom: false,
        };
        self.push_tab(name, Some(path.to_path_buf()), empty);
        let tab = &mut self.tabs[self.active];
        tab.language = Language::plain();
        tab.media = Some(media);
        Some(true)
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds() {
        assert_eq!(kind_of(Path::new("a/Logo.PNG")), Some(Kind::Picture));
        assert_eq!(kind_of(Path::new("clip.mp4")), Some(Kind::Player));
        assert_eq!(kind_of(Path::new("song.mp3")), Some(Kind::Player));
        assert_eq!(kind_of(Path::new("icon.svg")), None);
        assert_eq!(kind_of(Path::new("Makefile")), None);
    }

    #[test]
    fn file_urls() {
        let windows = Path::new(r"C:\Users\Me\My Videos\été.mp4");
        assert_eq!(
            file_url(windows),
            "file:///C:/Users/Me/My%20Videos/%C3%A9t%C3%A9.mp4"
        );
        assert_eq!(
            file_url(Path::new("/home/me/a#b.webm")),
            "file:///home/me/a%23b.webm"
        );
    }

    #[test]
    fn sizes() {
        assert_eq!(size_text(512), "512 B");
        assert_eq!(size_text(245_000), "245 KB");
        assert_eq!(size_text(3_400_000), "3.4 MB");
    }
}

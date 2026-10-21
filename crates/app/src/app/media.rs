//! Pictures, videos and sounds open in a tab of their own: a picture is drawn, a video or
//! a sound plays in the web view of the system.

use super::*;

/// What a tab shows in place of a text.
pub(super) enum Media {
    /// The picture as a texture; its size in pixels; the zoom, `None` to fit the view.
    Picture {
        texture: TextureHandle,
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

/// The picture at `path`, made a texture no larger than the graphics card takes.
fn picture(ctx: &Context, path: &Path) -> Result<Media, String> {
    // shortcut: decoded on the interface thread; a huge picture holds the window a moment.
    let decoded = image::open(path).map_err(|err| err.to_string())?;
    let size = [decoded.width() as usize, decoded.height() as usize];
    let most = ctx.input(|input| input.max_texture_side) as u32;
    let fitting = match size.iter().any(|side| *side as u32 > most) {
        true => decoded.resize(most, most, image::imageops::FilterType::Triangle),
        false => decoded,
    };
    let rgba = fitting.to_rgba8();
    let pixels = egui::ColorImage::from_rgba_unmultiplied(
        [rgba.width() as usize, rgba.height() as usize],
        rgba.as_raw(),
    );
    let options = egui::TextureOptions::LINEAR;
    let texture = ctx.load_texture(path.display().to_string(), pixels, options);
    Ok(Media::Picture {
        texture,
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
            Kind::Picture => match picture(ctx, path) {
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

    /// Tab `index`, a picture or a player, in the editor `second` or the first.
    pub(super) fn media_view(&mut self, ui: &mut Ui, index: usize, second: bool) {
        let palette = Palette::of(ui);
        let Some(path) = self.tabs[index].path.clone() else {
            return;
        };
        let bytes = std::fs::metadata(&path).map_or(0, |meta| meta.len());
        let Some(media) = &mut self.tabs[index].media else {
            return;
        };
        let Media::Picture {
            texture,
            size,
            zoom,
        } = media
        else {
            let rect = ui.available_rect_before_wrap();
            ui.allocate_rect(rect, Sense::hover());
            ui.painter().rect_filled(rect, 0.0, Color32::BLACK);
            // The web view plays it in the first editor; elsewhere, the system does.
            if cfg!(windows) && !second {
                self.player_place = Some((path, rect));
                return;
            }
            let mut play = false;
            ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                ui.centered_and_justified(|ui| {
                    let label = with_icon(icon::PLAY, &format!("Play {}", file_name(&path)));
                    play = ui.button(label).clicked();
                });
            });
            if play && let Err(err) = tools::open_in_browser(&path.display().to_string()) {
                self.toasts.error(err);
            }
            return;
        };
        let [width, height] = *size;
        let mut fit = false;
        let mut actual = false;
        let mut step = 1.0;
        ui.horizontal(|ui| {
            ui.add_space(10.0);
            let about = format!("{width} × {height}  ·  {}", size_text(bytes));
            ui.label(RichText::new(about).size(12.0).color(palette.text_dim));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(6.0);
                if widgets::small_icon_button(ui, icon::MAGNIFYING_GLASS_PLUS, "Zoom in").clicked()
                {
                    step = 1.25;
                }
                let out = widgets::small_icon_button(ui, icon::MAGNIFYING_GLASS_MINUS, "Zoom out");
                if out.clicked() {
                    step = 0.8;
                }
                actual = ui.selectable_label(*zoom == Some(1.0), "100%").clicked();
                fit = ui.selectable_label(zoom.is_none(), "Fit").clicked();
                if let Some(zoom) = zoom {
                    let percent = format!("{:.0}%", *zoom * 100.0);
                    ui.label(RichText::new(percent).size(12.0).color(palette.text_dim));
                }
            });
        });
        let view = ui.available_rect_before_wrap();
        ui.painter().rect_filled(view, 0.0, palette.canvas);
        let fitted = (view.width() / width as f32)
            .min(view.height() / height as f32)
            .min(8.0);
        // Ctrl and the wheel, or a pinch, zoom where the pointer is over the picture.
        let pinch = match ui.rect_contains_pointer(view) {
            true => ui.input(|input| input.zoom_delta()),
            false => 1.0,
        };
        let now = zoom.unwrap_or(fitted);
        if fit {
            *zoom = None;
        } else if actual {
            *zoom = Some(1.0);
        } else if step != 1.0 || pinch != 1.0 {
            *zoom = Some((now * step * pinch).clamp(0.02, 32.0));
        }
        let scale = zoom.unwrap_or(fitted);
        let shown = vec2(width as f32 * scale, height as f32 * scale);
        let texture = texture.clone();
        ScrollArea::both()
            .id_salt(("picture", index, second))
            .auto_shrink(false)
            .show(ui, |ui| {
                // Centred while it is smaller than the view.
                let room = ui.available_size().max(shown);
                let (rect, _) = ui.allocate_exact_size(room, Sense::hover());
                let place = Rect::from_center_size(rect.center(), shown);
                let image = egui::Image::new(&texture).fit_to_exact_size(shown);
                image.paint_at(ui, place);
            });
    }

    /// Lay the player over the place its tab was given this frame, or let it go.
    pub(super) fn place_player(&mut self, ctx: &Context, frame: &eframe::Frame) {
        let Some((path, rect)) = self.player_place.take() else {
            // Nothing playing hides: a video left behind would go on being heard.
            self.player = None;
            return;
        };
        let url = file_url(&path);
        let shown = self.player.as_ref().map(|(shown, _)| shown);
        if shown != Some(&url) && self.player_failed.as_ref() != Some(&url) {
            self.player = None;
            let waking = ctx.clone();
            match crate::webview::Web::open(frame, &url, move || waking.request_repaint()) {
                Ok(web) => self.player = Some((url, web)),
                Err(err) => {
                    self.toasts.error(err);
                    self.player_failed = Some(url);
                }
            }
        }
        let covered =
            ctx.any_popup_open() || ctx.memory(|memory| memory.top_modal_layer().is_some());
        if let Some((_, web)) = &mut self.player {
            if ctx.input(|input| input.pointer.any_pressed()) {
                web.release_keyboard();
            }
            web.place((!covered).then_some(rect), ctx.pixels_per_point());
        }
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

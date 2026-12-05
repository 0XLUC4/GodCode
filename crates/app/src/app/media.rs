//! Pictures, videos and sounds open in a tab of their own: a picture is drawn, a video or
//! a sound plays in the web view of the system.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Bounds, ClickEvent, DispatchPhase, Div, EntityId, InteractiveElement as _, IntoElement,
    MouseDownEvent, ParentElement as _, Pixels, ScrollEvent, StatefulInteractiveElement as _,
    Stateful, Styled as _, Window, canvas, div, img, px,
};

use super::view::Cx;
use super::*;
use crate::ui;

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

impl GodApp {
    /// Tab `index`, a picture or a player, in the editor `second` or the first.
    pub(super) fn media_view(&mut self, index: usize, second: bool, cx: &mut Cx) -> AnyElement {
        let p = ui::pal();
        let app = cx.entity_id();
        let tab = &self.tabs[index];
        let (Some(path), Some(media)) = (tab.path.clone(), &tab.media) else {
            return div().into_any_element();
        };
        // Where the view was laid out last: what fits in it, and where a player goes.
        let place = Id::new(("media", second));
        let room: Option<Rect> = self.ctx.data(|data| data.get_temp(place));
        let keeper = keep_bounds(&self.ctx, place, app);
        let Media::Picture { image, size, zoom } = media else {
            let view = div()
                .relative()
                .flex()
                .flex_1()
                .min_h_0()
                .items_center()
                .justify_center()
                .bg(gpui_kit::black())
                .child(keeper);
            // The web view plays it in the first editor; elsewhere, the system does.
            if cfg!(windows) && !second {
                if let Some(rect) = room {
                    self.player_place = Some((path, rect));
                }
                return view.child(hear_presses(&self.ctx, app)).into_any_element();
            }
            let play = ui::button("play-media", "")
                .child(ui::with_icon(icon::PLAY, format!("Play {}", file_name(&path))))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, _| {
                    if let Err(err) = tools::open_in_browser(&path.display().to_string()) {
                        this.toasts.error(err);
                    }
                }));
            return view.child(play).into_any_element();
        };
        let [width, height] = *size;
        let bytes = std::fs::metadata(&path).map_or(0, |meta| meta.len());
        let fitted = room.map_or(1.0, |room| {
            (room.width() / width as f32)
                .min(room.height() / height as f32)
                .min(8.0)
        });
        let scale = zoom.unwrap_or(fitted);
        let (shown_width, shown_height) = (width as f32 * scale, height as f32 * scale);
        let id = tab.id;
        let this = cx.entity().downgrade();
        let zooming = |change: fn(f32, &mut Option<f32>)| {
            let this = this.clone();
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                let _ = this.update(cx, |this, cx| {
                    this.zoom_picture(id, |zoom| change(fitted, zoom));
                    cx.notify();
                });
            }
        };
        let header = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .h(px(28.0))
            .pl(px(10.0))
            .pr(px(6.0))
            .text_size(px(12.0))
            .text_color(p.text_dim)
            .child(format!("{width} × {height}  ·  {}", size_text(bytes)))
            .child(div().flex_1())
            .children(zoom.map(|zoom| format!("{:.0}%", zoom * 100.0)))
            .child(
                choice("picture-fit", "Fit", zoom.is_none())
                    .on_click(zooming(|_, zoom| *zoom = None)),
            )
            .child(
                choice("picture-actual", "100%", *zoom == Some(1.0))
                    .on_click(zooming(|_, zoom| *zoom = Some(1.0))),
            )
            .child(
                ui::small_icon_button("picture-out", icon::MAGNIFYING_GLASS_MINUS, "Zoom out")
                    .on_click(zooming(|fitted, zoom| step(zoom, fitted, 0.8))),
            )
            .child(
                ui::small_icon_button("picture-in", icon::MAGNIFYING_GLASS_PLUS, "Zoom in")
                    .on_click(zooming(|fitted, zoom| step(zoom, fitted, 1.25))),
            );
        // Ctrl and the wheel zoom.
        let wheel = cx.listener(move |this, event: &ScrollEvent, _, cx| {
            if !event.modifiers.control {
                return;
            }
            let delta = f32::from(event.delta.pixel_delta(px(20.0)).y);
            this.zoom_picture(id, |zoom| step(zoom, fitted, (delta / 200.0).exp()));
            cx.notify();
            cx.stop_propagation();
        });
        // Centred while it is smaller than the view.
        let picture = div()
            .id(("picture", id))
            .size_full()
            .overflow_scroll()
            .on_scroll(wheel)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .min_w_full()
                    .min_h_full()
                    .child(
                        img(image.clone())
                            .flex_none()
                            .w(px(shown_width))
                            .h(px(shown_height)),
                    ),
            );
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(header)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .bg(p.canvas)
                    .child(keeper)
                    .child(picture),
            )
            .into_any_element()
    }

    /// Change the zoom of the picture of the tab `id`.
    fn zoom_picture(&mut self, id: u64, change: impl FnOnce(&mut Option<f32>)) {
        let tab = self.tabs.iter_mut().find(|tab| tab.id == id);
        if let Some(Media::Picture { zoom, .. }) = tab.and_then(|tab| tab.media.as_mut()) {
            change(zoom);
        }
    }

    /// Lay the player over the place its tab was given this frame, or let it go.
    pub(super) fn place_player(&mut self, window: &Window) {
        let Some((path, rect)) = self.player_place.take() else {
            // Nothing playing hides: a video left behind would go on being heard.
            self.player = None;
            return;
        };
        let url = file_url(&path);
        let shown = self.player.as_ref().map(|(shown, _)| shown);
        if shown != Some(&url) && self.player_failed.as_ref() != Some(&url) {
            self.player = None;
            let waking = self.ctx.clone();
            match crate::webview::Web::open(window, &url, move || waking.request_repaint()) {
                Ok(web) => self.player = Some((url, web)),
                Err(err) => {
                    self.toasts.error(err);
                    self.player_failed = Some(url);
                }
            }
        }
        // It is a window of its own, over what GPUI draws: it hides under dialogs.
        let covered = self.quick.is_some()
            || self.prompt.is_some()
            || self.closing.is_some()
            || self.fixes.is_some()
            || self.documentation.is_some();
        let pressed = self.ctx.input(|input| input.pointer.any_pressed());
        if let Some((_, web)) = &mut self.player {
            if pressed {
                web.release_keyboard();
            }
            web.place((!covered).then_some(rect), window.scale_factor());
        }
    }
}

/// Multiply `zoom` by `factor`; `fitted` is what it is while it fits the view.
fn step(zoom: &mut Option<f32>, fitted: f32, factor: f32) {
    *zoom = Some((zoom.unwrap_or(fitted) * factor).clamp(0.02, 32.0));
}

/// A label to click that shows whether it is the one chosen.
fn choice(id: &'static str, label: &'static str, on: bool) -> Stateful<Div> {
    let p = ui::pal();
    div()
        .id(id)
        .px_1p5()
        .rounded(px(4.0))
        .cursor_pointer()
        .when(on, |choice| choice.bg(p.selected).text_color(p.text))
        .hover(move |style| style.bg(p.hover))
        .child(label)
}

/// An empty layer over its parent that keeps in `ctx`, under `id`, where the parent was
/// laid out, and wakes the view `app` when that changed.
fn keep_bounds(ctx: &Context, id: Id, app: EntityId) -> impl IntoElement {
    let ctx = ctx.clone();
    let prepaint = move |bounds: Bounds<Pixels>, _: &mut Window, cx: &mut App| {
        let rect = Rect::from(bounds);
        let known: Option<Rect> = ctx.data(|data| data.get_temp(id));
        if known != Some(rect) {
            ctx.data_mut(|data| data.insert_temp(id, rect));
            cx.notify(app);
        }
    };
    canvas(prepaint, |_, _, _, _| {}).absolute().inset_0()
}

/// Tell `ctx` of any press in the window: the player then gives the keyboard back.
fn hear_presses(ctx: &Context, app: EntityId) -> impl IntoElement {
    let ctx = ctx.clone();
    let paint = move |_: Bounds<Pixels>, _: (), window: &mut Window, _: &mut App| {
        let ctx = ctx.clone();
        window.on_mouse_event(move |_: &MouseDownEvent, phase, _, cx| {
            if phase == DispatchPhase::Capture {
                ctx.pointer_mut(|pointer| pointer.pressed = true);
                cx.notify(app);
            }
        });
    };
    canvas(|_, _, _| {}, paint).absolute().inset_0()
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

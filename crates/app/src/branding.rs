//! Embedded logo assets.

use std::sync::Arc;

use gpui_kit::{Image, ImageFormat};

const LOGO_PNG: &[u8] = include_bytes!("../../../assets/logo.png");

/// The logo, for the welcome screen and the about dialog.
pub fn logo() -> Option<Arc<Image>> {
    Some(Arc::new(Image::from_bytes(ImageFormat::Png, LOGO_PNG.to_vec())))
}

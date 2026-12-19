//! Pictures from other sites: a GIF message's image and a link preview's picture.
//!
//! Loading one tells that site the viewer's address, so while "Load pictures and previews from
//! other sites" is off nothing may ask the media source for one: the row draws the GIF's link as
//! text, and the preview card keeps its words and no picture, as the web does. This module is the
//! only code in the list that calls [`MediaSource::gif`] or [`MediaSource::link_image`] (a webhook's
//! picture is one too). A test reads the sources to keep it so, and it doesn't call them unless
//! `allowed`.

use super::media::{MediaRef, MediaSource};
use semaphore_core::model::{GifEmbed, LinkPreviewView, WebhookView};

/// The widest and tallest a GIF is drawn, as the web's `GifEmbed` (`maxWidth: 400`,
/// `maxHeight: 300`). It is also the box held for one still loading, so the row only shrinks when
/// the picture arrives.
pub(crate) const GIF_MAX: (f32, f32) = (400., 300.);

/// A GIF message's picture: `None`, and no request, while pictures from other sites are off.
pub(crate) fn gif(allowed: bool, source: &dyn MediaSource, embed: &GifEmbed) -> Option<MediaRef> {
    allowed.then(|| source.gif(&embed.url))
}

/// A link preview's picture; `None` when the preview has none, or while pictures from other sites
/// are off (then no request is made).
pub(crate) fn link_image(
    allowed: bool,
    source: &dyn MediaSource,
    preview: &LinkPreviewView,
) -> Option<MediaRef> {
    let url = preview.image_url.as_deref().filter(|url| !url.is_empty())?;
    allowed.then(|| source.link_image(url))
}

/// A webhook's picture (`avatar_url`, a third-party URL, so it is the same kind as a link image);
/// `None` when it has none, or while pictures from other sites are off (then no request is made).
pub(crate) fn webhook_avatar(
    allowed: bool,
    source: &dyn MediaSource,
    webhook: &WebhookView,
) -> Option<MediaRef> {
    let url = webhook
        .avatar_url
        .as_deref()
        .filter(|url| !url.is_empty())?;
    allowed.then(|| source.link_image(url))
}

/// A GIF's box: its own size, scaled down to fit [`GIF_MAX`] keeping its shape, never up. A
/// picture with no size takes the whole box.
pub(crate) fn gif_box(width: f32, height: f32) -> (f32, f32) {
    if !(width.is_finite() && height.is_finite()) || width <= 0. || height <= 0. {
        return GIF_MAX;
    }
    let scale = (GIF_MAX.0 / width).min(GIF_MAX.1 / height).min(1.);
    // Never thinner than a pixel, however extreme the shape.
    ((width * scale).max(1.), (height * scale).max(1.))
}

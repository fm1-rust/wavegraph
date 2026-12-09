//! One shared wallpaper image per load, prepared independently of PCM decoding.

use alloc::sync::Arc;
use futures_channel::oneshot;
use gpui::{App, Context, Entity, ObjectFit, RenderImage, Task, Window, div, img, prelude::*};
use image::{DynamicImage, Frame, ImageDecoder as _, ImageReader, Limits, metadata::Orientation};
use std::io::Cursor;
use wavegraph_media::CoverArt;

pub(crate) struct Artwork {
    image: Option<Arc<RenderImage>>,
    _decode: Task<()>,
}

impl Artwork {
    pub(crate) fn has_image(&self) -> bool {
        self.image.is_some()
    }

    pub(crate) fn channel(cx: &mut App) -> (oneshot::Sender<Option<CoverArt>>, Entity<Self>) {
        let (send, receive) = oneshot::channel();
        let artwork = cx.new(|cx: &mut Context<Self>| {
            cx.on_release(|art, cx| {
                if let Some(image) = art.image.take() {
                    cx.drop_image(image, None);
                }
            })
            .detach();
            let decode = cx.spawn(async move |art, cx| {
                let Ok(Some(cover)) = receive.await else {
                    return;
                };
                let image = cx
                    .background_spawn(async move { decode_cover(cover) })
                    .await;
                if let Some(image) = image {
                    let _ = art.update(cx, |art, cx| {
                        art.image = Some(Arc::new(image));
                        cx.notify();
                    });
                }
            });
            Self {
                image: None,
                _decode: decode,
            }
        });
        (send, artwork)
    }
}

fn decode_cover(cover: CoverArt) -> Option<RenderImage> {
    let mut reader = ImageReader::new(Cursor::new(cover.data))
        .with_guessed_format()
        .ok()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(128 << 20);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().ok()?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    // DynamicImage::from_decoder allocates the output separately from decoder scratch.
    if decoder.total_bytes() > 64 << 20 {
        return None;
    }
    let mut image = DynamicImage::from_decoder(decoder).ok()?;
    image.apply_orientation(orientation);
    // A deck is at most 242 logical pixels wide. Retain detail for high-DPI displays.
    if image.width().max(image.height()) > 1024 {
        image = image.thumbnail(1024, 1024);
    }
    let mut pixels = image.into_rgba8();
    for pixel in pixels.pixels_mut() {
        pixel.0.swap(0, 2); // GPUI texture data is BGRA.
    }
    Some(RenderImage::new([Frame::new(pixels)]))
}

impl Render for Artwork {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .overflow_hidden()
            .when_some(self.image.clone(), |layer, image| {
                layer.child(
                    img(image)
                        .size_full()
                        .object_fit(ObjectFit::Cover)
                        .opacity(0.27),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sniffs_image_data_and_prepares_one_bounded_bgra_texture() -> image::ImageResult<()> {
        let mut png = Cursor::new(Vec::new());
        let pixels = image::RgbaImage::from_pixel(2048, 512, image::Rgba([255, 0, 32, 255]));
        pixels.write_to(&mut png, image::ImageFormat::Png)?;
        let cover = CoverArt {
            media_type: String::new(),
            data: png.into_inner(),
        };
        let texture = decode_cover(cover).expect("valid PNG with no MIME type");
        assert_eq!(texture.size(0), gpui::size(1024.into(), 256.into()));
        assert_eq!(
            texture.as_bytes(0).and_then(|bytes| bytes.get(..4)),
            Some([32, 0, 255, 255].as_slice())
        );
        Ok(())
    }

    #[test]
    fn corrupt_picture_is_an_empty_background() {
        assert!(
            decode_cover(CoverArt {
                media_type: "image/jpeg".into(),
                data: vec![0xff, 0xd8, 0xff, 0xe0],
            })
            .is_none()
        );
    }
}

//! Thumbnails: one small image per photo, made on the first request and then kept.
use crate::{Error, Result, State, auth::User, internal, items};
use axum::{
    extract::{Path as UrlPath, Query, State as Ax},
    http::{HeaderName, HeaderValue, StatusCode, header},
};
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use serde::Deserialize;
use std::{fs, io::BufReader, path::Path};

const SIDE: u32 = 480;

pub type Picture = ([(HeaderName, HeaderValue); 2], Vec<u8>);

pub async fn show(Ax(state): Ax<State>, user: User, UrlPath(id): UrlPath<String>, Query(q): Query<Wanted>) -> Result<Picture> {
    let item = items::readable(&state.db(), &user.id, &id)?;
    picture(&state, item, q).await
}
#[derive(Deserialize)]
pub struct Wanted {
    /// The expected content (`content`): the address changes with it, so the browser can keep the image.
    v: Option<String>,
}
/// Permissions on `item` must already have been checked.
pub async fn picture(state: &State, item: items::Item, q: Wanted) -> Result<Picture> {
    let none = || Error::new(StatusCode::NOT_FOUND, "No thumbnail for this file.");
    let content = item.content.ok_or_else(none)?;
    let path = path_of(&state.dir, &content);
    // No download for a mere thumbnail.
    if item.remote.is_some() && !items::path_of(&state.dir, &content).exists() {
        return Err(none());
    }
    if !path.exists() {
        // Decoding a photo takes memory: two at a time at most.
        let _permit = state.heavy.acquire().await.map_err(internal)?;
        let (source, target) = (items::path_of(&state.dir, &content), path.clone());
        tokio::task::spawn_blocking(move || {
            if target.exists() {
                return Ok(());
            }
            // Empty when the image is unreadable, so as not to start over on every display.
            let bytes = render(&source).unwrap_or_default();
            let partial = target.with_extension(crate::random::<8>());
            fs::write(&partial, bytes)?;
            fs::rename(partial, target)
        })
        .await
        .map_err(internal)??;
    }
    let bytes = tokio::fs::read(&path).await?;
    let mime = image::guess_format(&bytes).map_err(|_| none())?.to_mime_type();
    let cache = HeaderValue::from_static(if q.v == Some(content) { "private, max-age=604800, immutable" } else { "private, no-cache" });
    Ok(([(header::CONTENT_TYPE, HeaderValue::from_static(mime)), (header::CACHE_CONTROL, cache)], bytes))
}

pub fn path_of(dir: &Path, id: &str) -> std::path::PathBuf {
    dir.join("thumbnails").join(id)
}

fn render(source: &Path) -> image::ImageResult<Vec<u8>> {
    let mut reader = ImageReader::new(BufReader::new(fs::File::open(source)?)).with_guessed_format()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(20_000);
    limits.max_image_height = Some(20_000);
    limits.max_alloc = Some(400 << 20);
    reader.limits(limits);
    let mut decoder = reader.into_decoder()?;
    let orientation = decoder.orientation()?;
    let mut picture = DynamicImage::from_decoder(decoder)?;
    if picture.width().max(picture.height()) > SIDE {
        picture = picture.thumbnail(SIDE, SIDE);
    }
    picture.apply_orientation(orientation);
    let mut out = std::io::Cursor::new(vec![]);
    if picture.color().has_alpha() {
        picture.to_rgba8().write_to(&mut out, ImageFormat::Png)?;
    } else {
        picture.to_rgb8().write_to(&mut out, ImageFormat::Jpeg)?;
    }
    Ok(out.into_inner())
}

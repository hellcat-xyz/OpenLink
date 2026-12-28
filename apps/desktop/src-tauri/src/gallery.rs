//! Narrow IPC for the gallery and a private WebView video range endpoint.

use std::sync::{Arc, Mutex, PoisonError};

use openlink_core::engine::gallery::{Gallery, MAX_RANGE, Request};
use openlink_core::protocol::Key16;
use serde::{Deserialize, Serialize};
use tauri::http::{Method, Response, StatusCode, header};
use tauri::ipc::{InvokeResponseBody, IpcResponse};
use tauri::{AppHandle, Manager, State};

use crate::backend::Backend;

#[derive(Default)]
pub struct GalleryState(Mutex<Slot>);

#[derive(Default)]
struct Slot {
    generation: u32,
    lease: Option<Arc<Gallery>>,
    video: Option<Video>,
}

#[derive(Clone)]
struct Video {
    token: Key16,
    media: String,
    size: u64,
    mime: &'static str,
}

impl GalleryState {
    fn lock(&self) -> std::sync::MutexGuard<'_, Slot> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn lease(&self, viewer: u32) -> Result<Arc<Gallery>, String> {
        let state = self.lock();
        state
            .lease
            .as_ref()
            .filter(|lease| state.generation == viewer && !lease.closed())
            .cloned()
            .ok_or_else(|| "Gallery connection closed.".into())
    }
}

fn close(slot: &mut Slot) {
    if let Some(lease) = slot.lease.take() {
        lease.close();
    }
    slot.video = None;
}

pub fn viewer_gone(app: &AppHandle) {
    if let Some(state) = app.try_state::<GalleryState>() {
        close(&mut state.lock());
    }
}

#[derive(Deserialize, specta::Type)]
pub struct Query {
    view: String,
    album: Option<String>,
    search: String,
    sort: String,
    offset: u32,
}

#[derive(Deserialize, Serialize, specta::Type)]
pub struct Media {
    id: String,
    name: String,
    album: String,
    mime: String,
    video: bool,
    #[specta(type = u32)]
    size: f64,
    width: u32,
    height: u32,
    #[specta(type = u32)]
    added: f64,
    #[specta(type = u32)]
    captured: f64,
    #[specta(type = u32)]
    duration: f64,
}

#[derive(Deserialize, Serialize, specta::Type)]
pub struct Album {
    id: String,
    name: String,
    cover: String,
    count: u32,
}

#[derive(Deserialize, Serialize, specta::Type)]
pub struct GalleryPage {
    #[serde(default)]
    items: Vec<Media>,
    #[serde(default)]
    albums: Vec<Album>,
    next: Option<u32>,
    scope: String,
}

#[derive(Deserialize, Serialize, specta::Type)]
pub struct GalleryOffer {
    transfer: String,
    next: Option<u32>,
}

#[derive(specta::Type)]
#[specta(type = specta_typescript::Unknown)]
pub struct GalleryBytes(Vec<u8>);

impl IpcResponse for GalleryBytes {
    fn body(self) -> tauri::Result<InvokeResponseBody> {
        Ok(InvokeResponseBody::Raw(self.0))
    }
}

fn valid_id(id: &str) -> bool {
    Key16::from_wire(id).is_some()
}

const SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;

fn integer(value: f64, min: f64, max: f64) -> bool {
    value >= min && value <= max && value.fract() == 0.0
}

fn valid_mime(mime: &str) -> bool {
    mime.len() <= 70
        && mime
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"/+._-".contains(&c))
}

#[tauri::command]
pub async fn gallery_start(
    backend: State<'_, Backend>,
    state: State<'_, GalleryState>,
    device: String,
) -> Result<u32, String> {
    backend
        .with_engine(async |engine| {
            let mut slot = state.lock();
            close(&mut slot);
            let lease = engine
                .open_gallery(&device)
                .map_err(|error| error.to_string())?;
            slot.generation = slot.generation.wrapping_add(1);
            slot.lease = Some(Arc::new(lease));
            Ok(slot.generation)
        })
        .await
}

#[tauri::command]
pub fn gallery_stop(state: State<'_, GalleryState>, viewer: u32) {
    let mut slot = state.lock();
    if slot.generation == viewer {
        close(&mut slot);
    }
}

#[tauri::command]
pub async fn gallery_list(
    state: State<'_, GalleryState>,
    viewer: u32,
    query: Query,
) -> Result<GalleryPage, String> {
    if query.search.chars().count() > 128 || query.album.as_deref().is_some_and(|id| !valid_id(id))
    {
        return Err("Invalid gallery filter.".into());
    }
    let response = state
        .lease(viewer)?
        .request(Request::List {
            view: &query.view,
            album: query.album.as_deref(),
            search: &query.search,
            sort: &query.sort,
            offset: query.offset,
        })
        .await
        .map_err(|error| error.to_string())?;
    let page: GalleryPage =
        serde_json::from_slice(&response).map_err(|_| "Invalid gallery response.")?;
    if page.items.len() + page.albums.len() > 96
        || page
            .next
            .is_some_and(|next| next <= query.offset || next - query.offset != 96)
        || !matches!(
            page.scope.as_str(),
            "full" | "selected" | "photos" | "videos"
        )
        || page.items.iter().any(|m| {
            !valid_id(&m.id)
                || m.name.len() > 640
                || m.album.len() > 640
                || !valid_mime(&m.mime)
                || m.width > 100_000
                || m.height > 100_000
                || !integer(m.size, 1.0, SAFE_INTEGER)
                || !integer(m.added, 0.0, 253_402_300_799_999.0)
                || !integer(m.captured, 0.0, 253_402_300_799_999.0)
                || !integer(m.duration, 0.0, SAFE_INTEGER)
        })
        || page
            .albums
            .iter()
            .any(|a| !valid_id(&a.id) || !valid_id(&a.cover) || a.name.len() > 640 || a.count == 0)
    {
        return Err("Invalid gallery response.".into());
    }
    Ok(page)
}

#[tauri::command]
pub async fn gallery_thumbnail(
    state: State<'_, GalleryState>,
    viewer: u32,
    id: String,
) -> Result<GalleryBytes, String> {
    if !valid_id(&id) {
        return Err("Invalid media identifier.".into());
    }
    let bytes = state
        .lease(viewer)?
        .request(Request::Thumbnail { id: &id })
        .await
        .map_err(|error| error.to_string())?;
    if !bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        return Err("Invalid thumbnail.".into());
    }
    Ok(GalleryBytes(bytes))
}

#[tauri::command]
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub async fn gallery_read(
    state: State<'_, GalleryState>,
    viewer: u32,
    id: String,
    offset: f64,
    length: u32,
) -> Result<GalleryBytes, String> {
    if !valid_id(&id) || !integer(offset, 0.0, SAFE_INTEGER) {
        return Err("Invalid media range.".into());
    }
    state
        .lease(viewer)?
        .request(Request::Read {
            id: &id,
            offset: offset as u64,
            length,
        })
        .await
        .map(GalleryBytes)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn gallery_download(
    state: State<'_, GalleryState>,
    viewer: u32,
    ids: Vec<String>,
    album: Option<String>,
    offset: u32,
) -> Result<GalleryOffer, String> {
    if ids.len() > 64
        || ids.iter().any(|id| !valid_id(id))
        || album.as_deref().is_some_and(|id| !valid_id(id))
        || ids.is_empty() == album.is_none()
    {
        return Err("Invalid download selection.".into());
    }
    let response = state
        .lease(viewer)?
        .request(Request::Download {
            ids: &ids,
            album: album.as_deref(),
            offset,
        })
        .await
        .map_err(|error| error.to_string())?;
    let offer: GalleryOffer =
        serde_json::from_slice(&response).map_err(|_| "Invalid download response.")?;
    if !valid_id(&offer.transfer)
        || offer
            .next
            .is_some_and(|next| album.is_none() || next <= offset || next - offset != 64)
    {
        return Err("Invalid download response.".into());
    }
    Ok(offer)
}

#[tauri::command]
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub fn gallery_video(
    state: State<'_, GalleryState>,
    viewer: u32,
    id: String,
    size: f64,
    mime: String,
) -> Result<String, String> {
    let mime = match mime.as_str() {
        "video/mp4" => "video/mp4",
        "video/webm" => "video/webm",
        "video/ogg" => "video/ogg",
        "video/quicktime" => "video/quicktime",
        "video/3gpp" => "video/3gpp",
        "video/x-matroska" => "video/x-matroska",
        _ => {
            return Err(
                "This video format has no preview. Download the original to open it.".into(),
            );
        }
    };
    if !valid_id(&id) || !integer(size, 1.0, SAFE_INTEGER) {
        return Err("Invalid video.".into());
    }
    let mut slot = state.lock();
    if slot.generation != viewer || slot.lease.as_ref().is_none_or(|lease| lease.closed()) {
        return Err("Gallery connection closed.".into());
    }
    let token = Key16::random().ok_or("Could not start the video.")?;
    slot.video = Some(Video {
        token,
        media: id,
        size: size as u64,
        mime,
    });
    #[cfg(windows)]
    let origin = "http://gallery.localhost";
    #[cfg(not(windows))]
    let origin = "gallery://localhost";
    Ok(format!("{origin}/{}", token.to_wire()))
}

#[tauri::command]
pub fn gallery_close_video(state: State<'_, GalleryState>, viewer: u32, url: String) {
    let mut slot = state.lock();
    if slot.generation == viewer
        && slot.video.as_ref().is_some_and(|video| {
            url.rsplit_once('/')
                .is_some_and(|(_, token)| valid_id(token) && token == video.token.to_wire())
        })
    {
        slot.video = None;
    }
}

fn byte_range(value: Option<&str>, size: u64) -> Option<(u64, u64)> {
    if size == 0 {
        return None;
    }
    let Some(value) = value else {
        return Some((0, (MAX_RANGE as u64).min(size) - 1));
    };
    let (start, end) = value.strip_prefix("bytes=")?.split_once('-')?;
    let range = if start.is_empty() {
        let suffix = end.parse::<u64>().ok()?.min(size);
        if suffix == 0 {
            return None;
        }
        (size - suffix, size - 1)
    } else {
        let start = start.parse::<u64>().ok()?;
        let end = if end.is_empty() {
            size - 1
        } else {
            end.parse::<u64>().ok()?.min(size - 1)
        };
        (start, end)
    };
    if range.0 > range.1 {
        return None;
    }
    Some((range.0, range.1.min(range.0 + MAX_RANGE as u64 - 1)))
}

pub fn protocol(
    ctx: tauri::UriSchemeContext<'_, tauri::Wry>,
    request: tauri::http::Request<Vec<u8>>,
    responder: tauri::UriSchemeResponder,
) {
    let reject = |status| {
        Response::builder()
            .status(status)
            .header(header::CACHE_CONTROL, "no-store")
            .body(Vec::<u8>::new())
            .unwrap_or_default()
    };
    if ctx.webview_label() != "main"
        || !matches!(*request.method(), Method::GET | Method::HEAD)
        || request.uri().query().is_some()
    {
        responder.respond(reject(StatusCode::FORBIDDEN));
        return;
    }
    let Some(state) = ctx.app_handle().try_state::<GalleryState>() else {
        responder.respond(reject(StatusCode::NOT_FOUND));
        return;
    };
    let (lease, video) = {
        let slot = state.lock();
        (slot.lease.clone(), slot.video.clone())
    };
    let (Some(lease), Some(video)) = (lease, video) else {
        responder.respond(reject(StatusCode::NOT_FOUND));
        return;
    };
    if lease.closed()
        || request
            .uri()
            .path()
            .strip_prefix('/')
            .and_then(Key16::from_wire)
            != Some(video.token)
    {
        responder.respond(reject(StatusCode::NOT_FOUND));
        return;
    }
    let app = ctx.app_handle().clone();
    tauri::async_runtime::spawn(async move {
        let base = Response::builder()
            .header(header::CONTENT_TYPE, video.mime)
            .header(header::CACHE_CONTROL, "no-store")
            .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
            .header(header::ACCEPT_RANGES, "bytes");
        if request.method() == Method::HEAD {
            responder.respond(
                base.header(header::CONTENT_LENGTH, video.size)
                    .body(Vec::new())
                    .unwrap_or_default(),
            );
            return;
        }
        let range = request.headers().get(header::RANGE);
        let Some((start, end)) = byte_range(range.and_then(|h| h.to_str().ok()), video.size) else {
            responder.respond(
                base.status(StatusCode::RANGE_NOT_SATISFIABLE)
                    .header(header::CONTENT_RANGE, format!("bytes */{}", video.size))
                    .body(Vec::new())
                    .unwrap_or_default(),
            );
            return;
        };
        let length = u32::try_from(end - start + 1).unwrap_or_default();
        let Ok(bytes) = lease
            .request(Request::Read {
                id: &video.media,
                offset: start,
                length,
            })
            .await
        else {
            responder.respond(reject(StatusCode::SERVICE_UNAVAILABLE));
            return;
        };
        if lease.closed()
            || bytes.len() != length as usize
            || !app
                .state::<GalleryState>()
                .lock()
                .video
                .as_ref()
                .is_some_and(|current| current.token == video.token)
        {
            responder.respond(reject(StatusCode::NOT_FOUND));
            return;
        }
        responder.respond(
            base.status(StatusCode::PARTIAL_CONTENT)
                .header(
                    header::CONTENT_RANGE,
                    format!("bytes {start}-{end}/{}", video.size),
                )
                .header(header::CONTENT_LENGTH, length)
                .body(bytes)
                .unwrap_or_default(),
        );
    });
}

#[cfg(test)]
mod tests {
    use super::byte_range;

    #[test]
    fn gallery_ranges_are_bounded_and_seekable() {
        assert_eq!(byte_range(Some("bytes=200-"), 400), Some((200, 399)));
        assert_eq!(byte_range(Some("bytes=-20"), 400), Some((380, 399)));
        assert_eq!(byte_range(Some("bytes=5-9"), 400), Some((5, 9)));
        assert_eq!(byte_range(Some("bytes=399-500"), 400), Some((399, 399)));
        assert_eq!(byte_range(Some("bytes=400-"), 400), None);
        assert_eq!(byte_range(Some("bytes=10-5"), 400), None);
        assert_eq!(byte_range(Some("bytes=0-4,10-15"), 400), None);
        assert_eq!(
            byte_range(Some("bytes=0-"), 10_000_000),
            Some((0, 2_097_151))
        );
    }
}

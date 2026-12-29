use super::*;
use arcrelay_core::domain::clipboard::{
    ClipboardSensitiveSettings, ClipboardSummary, ClipboardTimelinePage, ClipboardTimelinePosition,
    ClipboardTimelineQuery,
};
use arcrelay_core::domain::input_control::simulated_key_strokes;
use image::ImageDecoder;

// Reject overlapping clipboard actions instead of queueing a stale paste to
// whichever application happens to be focused later.
static CLIPBOARD_ACTION: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub(super) fn begin_clipboard_action() -> Result<tokio::sync::MutexGuard<'static, ()>, String> {
    if crate::clipboard_drag::is_dragging() {
        return Err("clipboard drag already in progress".into());
    }
    CLIPBOARD_ACTION
        .try_lock()
        .map_err(|_| "clipboard action already in progress".to_string())
}

#[cfg(target_os = "macos")]
pub(super) type PasteTarget = crate::windowing::ClipboardPasteRecipient;
#[cfg(target_os = "windows")]
pub(super) type PasteTarget = crate::windowing::clipboard_windows_policy::ForegroundTarget;
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
#[derive(Clone, Copy)]
pub(super) struct PasteTarget;

pub(super) fn capture_paste_target(_app: &DesktopHost) -> Result<PasteTarget, String> {
    #[cfg(target_os = "macos")]
    return crate::windowing::clipboard_paste_recipient(_app).map_err(|error| error.to_string());
    #[cfg(target_os = "windows")]
    return crate::windowing::clipboard_windows::capture_paste_target();
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    Ok(PasteTarget)
}

fn paste_failure(stage: &'static str, error: impl std::fmt::Display) -> String {
    tracing::warn!(event = "clipboard.paste.failed", stage, %error, "clipboard insertion failed");
    error.to_string()
}

static CLIPBOARD_THUMBNAILS: OnceLock<Mutex<ClipboardThumbnailCache>> = OnceLock::new();
static CLIPBOARD_IMAGE_PREVIEWS: OnceLock<Mutex<ClipboardImagePreviewCache>> = OnceLock::new();
static CONTINUOUS_PASTE: OnceLock<Mutex<ContinuousPasteQueue>> = OnceLock::new();

const CLIPBOARD_THUMBNAIL_LIMIT: usize = 24;
const CLIPBOARD_THUMBNAIL_CACHE_BYTES: usize = 32 * 1024 * 1024;
const CLIPBOARD_IMAGE_PREVIEW_LIMIT: usize = 4;
const CLIPBOARD_IMAGE_PREVIEW_CACHE_BYTES: usize = 64 * 1024 * 1024;
const CLIPBOARD_IMAGE_PREVIEW_MAX_DIMENSION: u32 = 4_096;
static CLIPBOARD_CACHE_GENERATION: AtomicU64 = AtomicU64::new(0);
static CLIPBOARD_PREVIEW_SEQUENCE: AtomicU64 = AtomicU64::new(1);
static CLIPBOARD_IMAGE_JOBS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
const MAX_CLIPBOARD_DECODE_BYTES: u64 = 128 * 1024 * 1024;

#[derive(Default)]
struct ContinuousPasteQueue {
    items: Vec<ContinuousPasteItemInput>,
    index: usize,
    in_flight: bool,
    trigger_shortcut: String,
}

#[derive(Debug, Clone, serde::Deserialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct ContinuousPasteItemInput {
    pub id: u64,
    pub preview: String,
}

#[derive(Debug, Clone, Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct ContinuousPasteProgress {
    pub current: usize,
    pub total: usize,
    pub active: bool,
    pub next_preview: Option<String>,
    pub trigger_shortcut: String,
}

fn continuous_paste_queue() -> &'static Mutex<ContinuousPasteQueue> {
    CONTINUOUS_PASTE.get_or_init(|| Mutex::new(ContinuousPasteQueue::default()))
}

#[derive(Clone)]
struct CachedClipboardImage {
    path: String,
    bytes: usize,
}

#[derive(Default)]
struct ClipboardThumbnailCache {
    order: std::collections::VecDeque<u64>,
    values: HashMap<u64, CachedClipboardImage>,
    total_bytes: usize,
}

#[derive(Default)]
struct ClipboardImagePreviewCache {
    order: std::collections::VecDeque<u64>,
    values: HashMap<u64, CachedClipboardImage>,
    total_bytes: usize,
}

impl ClipboardThumbnailCache {
    fn get(&mut self, id: u64) -> Option<String> {
        let value = self.values.get(&id)?.path.clone();
        self.order.retain(|current| *current != id);
        self.order.push_back(id);
        Some(value)
    }

    fn insert(&mut self, id: u64, value: CachedClipboardImage) {
        if let Some(previous) = self.values.remove(&id) {
            self.total_bytes = self.total_bytes.saturating_sub(previous.bytes);
            remove_cached_clipboard_image(&previous);
        }
        self.values.insert(id, value);
        self.order.retain(|current| *current != id);
        self.order.push_back(id);
        self.total_bytes = self.values.values().map(|image| image.bytes).sum();
        while self.order.len() > CLIPBOARD_THUMBNAIL_LIMIT
            || self.total_bytes > CLIPBOARD_THUMBNAIL_CACHE_BYTES
        {
            if let Some(expired) = self.order.pop_front() {
                if let Some(expired_value) = self.values.remove(&expired) {
                    self.total_bytes = self.total_bytes.saturating_sub(expired_value.bytes);
                    remove_cached_clipboard_image(&expired_value);
                }
            }
        }
    }

    fn clear(&mut self) {
        for value in self.values.values() {
            remove_cached_clipboard_image(value);
        }
        self.order.clear();
        self.values.clear();
        self.total_bytes = 0;
    }
}

impl ClipboardImagePreviewCache {
    fn get(&mut self, id: u64) -> Option<String> {
        let value = self.values.get(&id)?.path.clone();
        self.order.retain(|current| *current != id);
        self.order.push_back(id);
        Some(value)
    }

    fn insert(&mut self, id: u64, value: CachedClipboardImage) {
        if let Some(previous) = self.values.remove(&id) {
            self.total_bytes = self.total_bytes.saturating_sub(previous.bytes);
            remove_cached_clipboard_image(&previous);
        }
        self.order.retain(|current| *current != id);
        if value.bytes > CLIPBOARD_IMAGE_PREVIEW_CACHE_BYTES {
            remove_cached_clipboard_image(&value);
            return;
        }
        self.total_bytes = self.total_bytes.saturating_add(value.bytes);
        self.values.insert(id, value);
        self.order.push_back(id);
        while self.order.len() > CLIPBOARD_IMAGE_PREVIEW_LIMIT
            || self.total_bytes > CLIPBOARD_IMAGE_PREVIEW_CACHE_BYTES
        {
            let Some(expired) = self.order.pop_front() else {
                break;
            };
            if let Some(expired_value) = self.values.remove(&expired) {
                self.total_bytes = self.total_bytes.saturating_sub(expired_value.bytes);
                remove_cached_clipboard_image(&expired_value);
            }
        }
    }

    fn clear(&mut self) {
        for value in self.values.values() {
            remove_cached_clipboard_image(value);
        }
        self.order.clear();
        self.values.clear();
        self.total_bytes = 0;
    }
}

fn remove_cached_clipboard_image(value: &CachedClipboardImage) {
    if let Err(error) = std::fs::remove_file(&value.path) {
        if error.kind() != std::io::ErrorKind::NotFound {
            tracing::debug!(
                event = "clipboard.preview_cache.remove_failed",
                %error,
                "could not remove cached clipboard image"
            );
        }
    }
}

fn clipboard_preview_directory(_app: &DesktopHost) -> Result<PathBuf, String> {
    crate::host::cache_dir()
        .map(|directory| directory.join("clipboard-previews"))
        .map_err(|error| error.to_string())
}

pub fn prepare_clipboard_preview_cache(app: &DesktopHost) -> Result<(), String> {
    let directory = clipboard_preview_directory(app)?;
    if directory.exists() {
        if let Err(error) = std::fs::remove_dir_all(&directory) {
            tracing::warn!(
                event = "clipboard.preview_cache.cleanup_failed",
                %error,
                "could not clear stale clipboard previews"
            );
        }
    }
    std::fs::create_dir_all(&directory).map_err(|error| error.to_string())
}

fn persist_clipboard_image(
    directory: &Path,
    id: u64,
    kind: &str,
    bytes: Vec<u8>,
) -> Result<CachedClipboardImage, String> {
    std::fs::create_dir_all(directory).map_err(|error| error.to_string())?;
    let sequence = CLIPBOARD_PREVIEW_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let path = directory.join(format!("{id}-{kind}-{sequence}.png"));
    std::fs::write(&path, &bytes).map_err(|error| error.to_string())?;
    Ok(CachedClipboardImage {
        path: path.to_string_lossy().into_owned(),
        bytes: bytes.len(),
    })
}

pub fn clear_clipboard_thumbnail_cache() {
    CLIPBOARD_CACHE_GENERATION.fetch_add(1, Ordering::AcqRel);
    if let Some(cache) = CLIPBOARD_THUMBNAILS.get() {
        cache
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clear();
    }
    if let Some(cache) = CLIPBOARD_IMAGE_PREVIEWS.get() {
        cache
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clear();
    }
}

#[derive(Debug, Clone, serde::Deserialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct ClipboardCursorInput {
    pub sort_at_ms: i64,
    pub id: u64,
}

#[derive(Debug, Clone, Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct ClipboardCursorView {
    pub sort_at_ms: i64,
    pub id: u64,
}

#[derive(Debug, Clone, Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct ClipboardItemView {
    pub id: u64,
    pub kind: ClipboardContentKind,
    pub preview: String,
    pub source_app: Option<String>,
    pub first_captured_at_ms: i64,
    pub captured_at_ms: i64,
    pub updated_at_ms: i64,
    pub size_bytes: u64,
    pub character_count: Option<u64>,
    pub item_count: u32,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub sensitive: bool,
    pub favorite: bool,
    pub labels: Vec<ClipboardLabel>,
    pub available: bool,
    pub sync_id: String,
    pub source_device_name: Option<String>,
    pub text_syntax: arcrelay_core::domain::clipboard::ClipboardTextSyntax,
}

#[derive(Debug, Clone, Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct ClipboardHistoryView {
    pub revision: u64,
    pub entries: Vec<ClipboardItemView>,
    pub next_cursor: Option<ClipboardCursorView>,
    pub total_count: Option<u64>,
}

#[derive(Debug, Clone, serde::Deserialize, ts_rs::TS)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ClipboardTimelinePositionInput {
    Around { id: u64 },
    Newer { cursor: ClipboardCursorInput },
    Older { cursor: ClipboardCursorInput },
}

#[derive(Debug, Clone, Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct ClipboardTimelineView {
    pub revision: u64,
    pub entries: Vec<ClipboardItemView>,
    pub anchor: Option<ClipboardCursorView>,
    pub newer_cursor: Option<ClipboardCursorView>,
    pub older_cursor: Option<ClipboardCursorView>,
    pub total_count: u64,
}

impl From<ClipboardCursor> for ClipboardCursorView {
    fn from(cursor: ClipboardCursor) -> Self {
        Self {
            sort_at_ms: cursor.sort_at_ms,
            id: cursor.id,
        }
    }
}

impl From<ClipboardSummary> for ClipboardItemView {
    fn from(entry: ClipboardSummary) -> Self {
        Self {
            id: entry.id,
            kind: entry.kind,
            preview: entry.preview,
            source_app: entry.source_app,
            first_captured_at_ms: entry.first_captured_at.timestamp_millis(),
            captured_at_ms: entry.captured_at.timestamp_millis(),
            updated_at_ms: entry
                .last_used_at
                .unwrap_or(entry.captured_at)
                .max(entry.captured_at)
                .timestamp_millis(),
            size_bytes: entry.size_bytes,
            character_count: entry.character_count,
            item_count: entry.item_count,
            width: entry.width,
            height: entry.height,
            sensitive: entry.sensitive,
            favorite: entry.favorite,
            labels: entry.labels,
            available: entry.available,
            sync_id: entry.sync_id,
            source_device_name: entry.source_device_name,
            text_syntax: entry.text_syntax,
        }
    }
}

impl From<ClipboardTimelinePage> for ClipboardTimelineView {
    fn from(page: ClipboardTimelinePage) -> Self {
        Self {
            revision: page.revision,
            entries: page
                .entries
                .into_iter()
                .map(ClipboardItemView::from)
                .collect(),
            anchor: page.anchor.map(ClipboardCursorView::from),
            newer_cursor: page.newer_cursor.map(ClipboardCursorView::from),
            older_cursor: page.older_cursor.map(ClipboardCursorView::from),
            total_count: page.total_count,
        }
    }
}

#[arcrelay_desktop_ipc::command]
pub async fn clipboard_timeline(
    state: State<'_, DesktopState>,
    position: ClipboardTimelinePositionInput,
    sort_by: ClipboardSortPreference,
    limit: Option<usize>,
) -> Result<Option<ClipboardTimelineView>, String> {
    crate::presence_access::require_clipboard_access(&state)?;
    let cursor = |value: ClipboardCursorInput| ClipboardCursor {
        sort_at_ms: value.sort_at_ms,
        id: value.id,
    };
    let query = ClipboardTimelineQuery {
        position: match position {
            ClipboardTimelinePositionInput::Around { id } => {
                ClipboardTimelinePosition::AroundId(id)
            }
            ClipboardTimelinePositionInput::Newer { cursor: value } => {
                ClipboardTimelinePosition::NewerThan(cursor(value))
            }
            ClipboardTimelinePositionInput::Older { cursor: value } => {
                ClipboardTimelinePosition::OlderThan(cursor(value))
            }
        },
        sort_by: match sort_by {
            ClipboardSortPreference::CreatedAt => ClipboardSortBy::CreatedAt,
            ClipboardSortPreference::UpdatedAt => ClipboardSortBy::UpdatedAt,
        },
        limit: limit.unwrap_or(30).clamp(1, 60),
    };
    state
        .clipboard
        .timeline(query)
        .await
        .map(|page| page.map(ClipboardTimelineView::from))
        .map_err(|error| error.to_string())
}

#[arcrelay_desktop_ipc::command]
pub async fn clipboard_history(
    state: State<'_, DesktopState>,
    search: Option<String>,
    kind: Option<ClipboardContentKind>,
    favorite_only: bool,
    label_ids: Option<Vec<String>>,
    cursor: Option<ClipboardCursorInput>,
    limit: Option<usize>,
) -> Result<ClipboardHistoryView, String> {
    crate::presence_access::require_clipboard_access(&state)?;
    let clipboard = state.clipboard.clone();
    let sort_by = match state.settings.snapshot().clipboard_sort_by {
        ClipboardSortPreference::CreatedAt => ClipboardSortBy::CreatedAt,
        ClipboardSortPreference::UpdatedAt => ClipboardSortBy::UpdatedAt,
    };
    let query = ClipboardQuery {
        include_total_count: cursor.is_none(),
        limit: limit.unwrap_or(60).clamp(1, 120),
        cursor: cursor.map(|value| ClipboardCursor {
            sort_at_ms: value.sort_at_ms,
            id: value.id,
        }),
        search: search.filter(|value| !value.trim().is_empty()),
        kinds: kind.into_iter().collect(),
        favorite_only,
        label_ids: label_ids.unwrap_or_default(),
        sort_by,
    };
    let (revision, page) = tokio::try_join!(clipboard.revision(), clipboard.history(query))
        .map_err(|error| error.to_string())?;
    Ok(ClipboardHistoryView {
        revision,
        entries: page
            .entries
            .into_iter()
            .map(ClipboardItemView::from)
            .collect(),
        next_cursor: page.next_cursor.map(|value| ClipboardCursorView {
            sort_at_ms: value.sort_at_ms,
            id: value.id,
        }),
        total_count: page.total_count,
    })
}

#[arcrelay_desktop_ipc::command]
pub fn clipboard_target_application(
    app: DesktopHost,
    state: State<'_, DesktopState>,
) -> Result<Option<crate::windowing::ClipboardTargetApplication>, String> {
    crate::presence_access::require_clipboard_access(&state)?;
    crate::windowing::clipboard_target_application(&app).map_err(|error| error.to_string())
}

#[arcrelay_desktop_ipc::command]
pub async fn clipboard_app_pins(
    state: State<'_, DesktopState>,
    app_id: String,
    search: Option<String>,
    label_ids: Option<Vec<String>>,
) -> Result<Vec<ClipboardItemView>, String> {
    crate::presence_access::require_clipboard_access(&state)?;
    if app_id.trim().is_empty() || app_id.len() > 1024 {
        return Err("invalid clipboard application".into());
    }
    let mut query = ClipboardQuery::recent(200);
    query.search = search;
    query.label_ids = label_ids.unwrap_or_default();
    state
        .clipboard
        .app_pins(app_id, query)
        .await
        .map(|entries| entries.into_iter().map(ClipboardItemView::from).collect())
        .map_err(|error| error.to_string())
}

#[arcrelay_desktop_ipc::command]
pub async fn clipboard_set_app_pin(
    app: DesktopHost,
    state: State<'_, DesktopState>,
    id: u64,
    app_id: String,
    pinned: bool,
) -> Result<(), String> {
    crate::presence_access::require_clipboard_access(&state)?;
    let current =
        crate::windowing::clipboard_target_application(&app).map_err(|error| error.to_string())?;
    if current.as_ref().map(|app| app.id.as_str()) != Some(app_id.as_str()) {
        return Err("foreground application changed; clipboard pin cancelled".into());
    }
    state
        .clipboard
        .set_app_pin(id, app_id, pinned)
        .await
        .map_err(|error| error.to_string())
}

#[arcrelay_desktop_ipc::command]
pub async fn clipboard_thumbnail(
    app: DesktopHost,
    state: State<'_, DesktopState>,
    id: u64,
) -> Result<Option<String>, String> {
    crate::presence_access::require_clipboard_access(&state)?;
    // Admit work before loading the database BLOB, including non-UI callers.
    let _slot = CLIPBOARD_IMAGE_JOBS
        .acquire()
        .await
        .map_err(|e| e.to_string())?;
    let cache = CLIPBOARD_THUMBNAILS.get_or_init(|| Mutex::new(ClipboardThumbnailCache::default()));
    if let Some(value) = cache
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .get(id)
    {
        return Ok(Some(value));
    }
    let generation = CLIPBOARD_CACHE_GENERATION.load(Ordering::Acquire);
    let Some(png) = state
        .clipboard
        .image_png(id)
        .await
        .map_err(|error| error.to_string())?
    else {
        return Ok(None);
    };
    let directory = clipboard_preview_directory(&app)?;
    let work = state
        .modules
        .content_resources()
        .work(clipboard_image_work_bytes(&png)?)
        .await
        .map_err(|error| error.to_string())?;
    let cached = crate::application_runtime::spawn_blocking(move || {
        let _slot = _slot;
        let _work = work;
        let encoded = build_clipboard_thumbnail(&png)?;
        persist_clipboard_image(&directory, id, "thumbnail", encoded)
    })
    .await
    .map_err(|error| error.to_string())??;
    let path = cached.path.clone();
    let mut cache = cache.lock().unwrap_or_else(|error| error.into_inner());
    if generation != CLIPBOARD_CACHE_GENERATION.load(Ordering::Acquire) {
        remove_cached_clipboard_image(&cached);
        return Ok(None);
    }
    cache.insert(id, cached);
    Ok(Some(path))
}

#[arcrelay_desktop_ipc::command]
pub async fn clipboard_image_preview(
    app: DesktopHost,
    state: State<'_, DesktopState>,
    id: u64,
) -> Result<Option<String>, String> {
    crate::presence_access::require_clipboard_access(&state)?;
    let _slot = CLIPBOARD_IMAGE_JOBS
        .acquire()
        .await
        .map_err(|e| e.to_string())?;
    let cache =
        CLIPBOARD_IMAGE_PREVIEWS.get_or_init(|| Mutex::new(ClipboardImagePreviewCache::default()));
    if let Some(value) = cache
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .get(id)
    {
        return Ok(Some(value));
    }
    let generation = CLIPBOARD_CACHE_GENERATION.load(Ordering::Acquire);
    let Some(png) = state
        .clipboard
        .image_png(id)
        .await
        .map_err(|error| error.to_string())?
    else {
        return Ok(None);
    };
    let directory = clipboard_preview_directory(&app)?;
    let work = state
        .modules
        .content_resources()
        .work(clipboard_image_work_bytes(&png)?)
        .await
        .map_err(|error| error.to_string())?;
    let cached = crate::application_runtime::spawn_blocking(move || {
        let _slot = _slot;
        let _work = work;
        let encoded = build_clipboard_image_preview(&png)?;
        persist_clipboard_image(&directory, id, "preview", encoded)
    })
    .await
    .map_err(|error| error.to_string())??;
    let path = cached.path.clone();
    let mut cache = cache.lock().unwrap_or_else(|error| error.into_inner());
    if generation != CLIPBOARD_CACHE_GENERATION.load(Ordering::Acquire) {
        remove_cached_clipboard_image(&cached);
        return Ok(None);
    }
    cache.insert(id, cached);
    Ok(Some(path))
}

#[arcrelay_desktop_ipc::command]
pub async fn clipboard_image_ocr(
    state: State<'_, DesktopState>,
    id: u64,
) -> Result<Option<ClipboardImageOcr>, String> {
    crate::presence_access::require_clipboard_access(&state)?;
    state
        .clipboard
        .image_ocr(id)
        .await
        .map_err(|error| error.to_string())
}

pub(crate) async fn add_received_files(
    state: &DesktopState,
    paths: Vec<String>,
) -> Result<(), String> {
    let _action = CLIPBOARD_ACTION.lock().await;
    let settings = state.settings.snapshot();
    if !settings.clipboard_enabled
        || !settings.clipboard_receive_files
        || crate::presence_access::clipboard_locked(state)
    {
        return Ok(());
    }
    state
        .clipboard
        .set_files(paths)
        .await
        .map_err(|error| error.to_string())
}

#[arcrelay_desktop_ipc::command]
pub async fn clipboard_text_preview(
    state: State<'_, DesktopState>,
    id: u64,
    format: Option<arcrelay_core::domain::clipboard::ClipboardTextFormat>,
) -> Result<arcrelay_core::domain::clipboard::ClipboardTextPreview, String> {
    crate::presence_access::require_clipboard_access(&state)?;
    let preview = state
        .clipboard
        .text_preview(id, format)
        .await
        .map_err(|error| error.to_string())?;
    crate::presence_access::require_clipboard_access(&state)?;
    Ok(preview)
}

#[arcrelay_desktop_ipc::command]
pub async fn clipboard_file_names(
    state: State<'_, DesktopState>,
    id: u64,
) -> Result<Vec<String>, String> {
    crate::presence_access::require_clipboard_access(&state)?;
    // Read the stored snapshot without probing the filesystem, activating the
    // record, or extending retention. Missing files still have useful names.
    let record = state
        .clipboard
        .export_records(vec![id])
        .await
        .map_err(|error| error.to_string())?
        .pop()
        .ok_or("clipboard source is unavailable")?;
    crate::presence_access::require_clipboard_access(&state)?;
    clipboard_file_names_from_record(record)
}

fn clipboard_file_names_from_record(
    record: arcrelay_core::domain::clipboard::ClipboardExportRecord,
) -> Result<Vec<String>, String> {
    if record.sensitive {
        return Err("sensitive clipboard content is hidden".into());
    }
    let arcrelay_core::domain::clipboard::ClipboardPayload::Files(paths) = record.payload else {
        return Err("clipboard record does not contain files".into());
    };
    // These are source-device paths: use the host's path semantics and expose
    // only the basename, never the private parent directory.
    Ok(paths
        .into_iter()
        .map(|path| {
            Path::new(&path)
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| "File".to_string())
        })
        .collect())
}

#[arcrelay_desktop_ipc::command]
pub async fn clipboard_html_preview(
    state: State<'_, DesktopState>,
    id: u64,
) -> Result<Option<String>, String> {
    crate::presence_access::require_clipboard_access(&state)?;
    // The UI cache is keyed by content revision. Avoid a second cache keyed
    // only by ID, which would serve pre-edit HTML after synchronized updates.
    state
        .clipboard
        .safe_html_preview(id)
        .await
        .map_err(|error| error.to_string())
}

fn clipboard_image_work_bytes(png: &[u8]) -> Result<u64, String> {
    let decoder = image::codecs::png::PngDecoder::new(std::io::Cursor::new(png))
        .map_err(|error| error.to_string())?;
    let (width, height) = decoder.dimensions();
    let decoded = decoder
        .total_bytes()
        .max(u64::from(width) * u64::from(height) * 4);
    if width > 16_384 || height > 16_384 || decoded > MAX_CLIPBOARD_DECODE_BYTES {
        return Err("clipboard image exceeds decoded image budget".into());
    }
    // Source, resize/conversion workspace and encoded output can overlap.
    Ok(decoded * 3 + png.len() as u64 * 2 + 8 * 1024 * 1024)
}

fn decode_clipboard_image(png: &[u8]) -> Result<image::DynamicImage, String> {
    clipboard_image_work_bytes(png)?;
    let mut reader =
        image::ImageReader::with_format(std::io::Cursor::new(png), image::ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16_384);
    limits.max_image_height = Some(16_384);
    limits.max_alloc = Some(MAX_CLIPBOARD_DECODE_BYTES);
    reader.limits(limits);
    reader.decode().map_err(|error| error.to_string())
}

fn build_clipboard_thumbnail(png: &[u8]) -> Result<Vec<u8>, String> {
    let image = decode_clipboard_image(png)?;
    let thumbnail = image.thumbnail(720, 360).into_rgba8();
    encode_png(thumbnail)
}

fn build_clipboard_image_preview(png: &[u8]) -> Result<Vec<u8>, String> {
    let image = decode_clipboard_image(png)?;
    let preview = if image.width() > CLIPBOARD_IMAGE_PREVIEW_MAX_DIMENSION
        || image.height() > CLIPBOARD_IMAGE_PREVIEW_MAX_DIMENSION
    {
        image.resize(
            CLIPBOARD_IMAGE_PREVIEW_MAX_DIMENSION,
            CLIPBOARD_IMAGE_PREVIEW_MAX_DIMENSION,
            image::imageops::FilterType::Lanczos3,
        )
    } else {
        image
    }
    .into_rgba8();
    encode_png(preview)
}

fn encode_png(image: RgbaImage) -> Result<Vec<u8>, String> {
    let (width, height) = image.dimensions();
    let mut encoded = Vec::new();
    image::codecs::png::PngEncoder::new(&mut encoded)
        .write_image(
            image.as_raw(),
            width,
            height,
            image::ExtendedColorType::Rgba8,
        )
        .map_err(|error| error.to_string())?;
    Ok(encoded)
}

#[cfg(test)]
mod clipboard_image_preview_tests {
    use super::*;

    fn source_png(width: u32, height: u32) -> Vec<u8> {
        let image = RgbaImage::from_pixel(width, height, image::Rgba([36, 94, 201, 255]));
        encode_png(image).expect("encode source image")
    }

    fn decoded_dimensions(bytes: &[u8]) -> (u32, u32) {
        let image = image::load_from_memory(bytes).expect("load preview");
        (image.width(), image.height())
    }

    #[test]
    fn overlapping_clipboard_actions_are_rejected_and_guard_releases() {
        let first = begin_clipboard_action().expect("first action");
        assert!(begin_clipboard_action().is_err());
        drop(first);
        assert!(begin_clipboard_action().is_ok());
    }

    #[test]
    fn high_resolution_preview_keeps_source_resolution_below_limit() {
        let png = source_png(1_600, 900);
        let thumbnail = build_clipboard_thumbnail(&png).expect("build thumbnail");
        let preview = build_clipboard_image_preview(&png).expect("build image preview");

        assert_eq!(decoded_dimensions(&thumbnail), (640, 360));
        assert_eq!(decoded_dimensions(&preview), (1_600, 900));
    }

    #[test]
    fn high_resolution_preview_bounds_oversized_images() {
        let png = source_png(4_200, 420);
        let preview = build_clipboard_image_preview(&png).expect("build image preview");
        let (width, height) = decoded_dimensions(&preview);

        assert_eq!(width, CLIPBOARD_IMAGE_PREVIEW_MAX_DIMENSION);
        assert!(height <= 410);
    }

    #[test]
    fn image_admission_uses_decoded_size_and_rejects_invalid_dimensions() {
        let png = source_png(1_600, 900);
        let cost = clipboard_image_work_bytes(&png).unwrap();
        assert!(cost >= 1_600 * 900 * 4 * 3);
        assert!(cost > png.len() as u64);
        let too_wide = source_png(16_385, 1);
        assert!(clipboard_image_work_bytes(&too_wide).is_err());
        assert!(build_clipboard_thumbnail(&too_wide).is_err());
        assert!(clipboard_image_work_bytes(b"invalid png").is_err());
    }
}

#[arcrelay_desktop_ipc::command]
pub async fn clipboard_copy_record(state: State<'_, DesktopState>, id: u64) -> Result<(), String> {
    crate::presence_access::require_clipboard_access(&state)?;
    let _action = begin_clipboard_action()?;
    state
        .clipboard
        .copy_record(id)
        .await
        .map_err(|error| error.to_string())?;
    crate::sound::play(crate::sound::SoundEvent::ClipboardUsed);
    Ok(())
}

#[arcrelay_desktop_ipc::command]
pub async fn clipboard_copy_text(
    state: State<'_, DesktopState>,
    content: String,
) -> Result<(), String> {
    crate::presence_access::require_clipboard_access(&state)?;
    let _action = begin_clipboard_action()?;
    if content.is_empty() {
        return Err("cannot copy empty text".to_string());
    }
    state
        .clipboard
        .set_text(&content)
        .await
        .map_err(|error| error.to_string())?;
    crate::sound::play(crate::sound::SoundEvent::ClipboardUsed);
    Ok(())
}

#[arcrelay_desktop_ipc::command]
pub async fn clipboard_paste_text(
    state: State<'_, DesktopState>,
    app: DesktopHost,
    content: String,
) -> Result<(), String> {
    crate::presence_access::require_clipboard_access(&state)?;
    let _action = begin_clipboard_action()?;
    if content.is_empty() {
        return Err("cannot paste empty text".to_string());
    }
    require_input_permission(&state, &app).await?;
    let target = capture_paste_target(&app)?;
    state
        .clipboard
        .set_text(&content)
        .await
        .map_err(|error| error.to_string())?;
    let restore_pinned_panel = prepare_window_and_wait_for_paste(&app, target).await?;
    let paste_result = state
        .clipboard
        .paste_prepared(ClipboardContentKind::Text)
        .await
        .map_err(|error| error.to_string());
    let restore_result =
        crate::windowing::restore_clipboard_window_after_paste(&app, restore_pinned_panel)
            .map_err(|error| error.to_string());
    if let Err(error) = paste_result {
        if let Err(restore_error) = restore_result {
            tracing::warn!(%restore_error, "failed to restore pinned clipboard panel");
        }
        return Err(error);
    }
    restore_result?;
    crate::sound::play(crate::sound::SoundEvent::ClipboardUsed);
    Ok(())
}

#[arcrelay_desktop_ipc::command]
pub async fn clipboard_paste_record(
    state: State<'_, DesktopState>,
    app: DesktopHost,
    id: u64,
) -> Result<(), String> {
    paste_clipboard_record(
        &state,
        &app,
        id,
        arcrelay_core::domain::clipboard::ClipboardPasteMode::Source,
    )
    .await
}

#[arcrelay_desktop_ipc::command]
pub async fn clipboard_paste_record_as(
    state: State<'_, DesktopState>,
    app: DesktopHost,
    id: u64,
    mode: arcrelay_core::domain::clipboard::ClipboardPasteMode,
) -> Result<(), String> {
    paste_clipboard_record(&state, &app, id, mode).await
}

#[arcrelay_desktop_ipc::command]
pub async fn clipboard_type_record_as_keys(
    state: State<'_, DesktopState>,
    app: DesktopHost,
    id: u64,
) -> Result<(), String> {
    crate::presence_access::require_clipboard_access(&state)?;
    let _action = begin_clipboard_action()?;
    tracing::debug!(
        event = "clipboard.keyboard_type.requested",
        id,
        "simulated keyboard input requested"
    );
    require_input_permission(&state, &app)
        .await
        .map_err(|error| paste_failure("permission", error))?;
    let target = capture_paste_target(&app).map_err(|error| paste_failure("target", error))?;
    let text = state
        .clipboard
        .text_content(id)
        .await
        .map_err(|error| paste_failure("read", error))?;
    simulated_key_strokes(&text).map_err(|error| paste_failure("validate", error))?;

    let restore_pinned_panel = prepare_window_and_wait_for_paste(&app, target)
        .await
        .map_err(|error| paste_failure("focus", error))?;
    let type_result = state
        .clipboard
        .type_text_as_keys(&text)
        .await
        .map_err(|error| paste_failure("keyboard", error));
    let restore_result =
        crate::windowing::restore_clipboard_window_after_paste(&app, restore_pinned_panel)
            .map_err(|error| paste_failure("focus_restore", error));
    if let Err(error) = type_result {
        if let Err(restore_error) = restore_result {
            tracing::warn!(%restore_error, "failed to restore pinned clipboard panel");
        }
        return Err(error);
    }
    restore_result?;
    crate::sound::play(crate::sound::SoundEvent::ClipboardUsed);
    Ok(())
}

async fn paste_clipboard_record(
    state: &DesktopState,
    app: &DesktopHost,
    id: u64,
    mode: arcrelay_core::domain::clipboard::ClipboardPasteMode,
) -> Result<(), String> {
    crate::presence_access::require_clipboard_access(state)?;
    let _action = begin_clipboard_action()?;
    tracing::debug!(
        event = "clipboard.paste.requested",
        id,
        ?mode,
        "clipboard insertion requested"
    );
    require_input_permission(state, app)
        .await
        .map_err(|error| paste_failure("permission", error))?;
    let target = capture_paste_target(app).map_err(|error| paste_failure("target", error))?;
    // Resolve conversions such as image OCR before hiding the panel. If
    // preparation fails, the caller can keep the error visible in the window.
    let kind = state
        .clipboard
        .prepare_record_as(id, mode)
        .await
        .map_err(|error| paste_failure("write", error))?;
    let restore_pinned_panel = prepare_window_and_wait_for_paste(app, target)
        .await
        .map_err(|error| paste_failure("focus", error))?;
    let paste_result = state
        .clipboard
        .paste_prepared(kind)
        .await
        .map_err(|error| paste_failure("shortcut", error));
    let restore_result =
        crate::windowing::restore_clipboard_window_after_paste(app, restore_pinned_panel)
            .map_err(|error| paste_failure("focus_restore", error));
    if let Err(error) = paste_result {
        if let Err(restore_error) = restore_result {
            tracing::warn!(%restore_error, "failed to restore pinned clipboard panel");
        }
        return Err(error);
    }
    restore_result?;
    crate::sound::play(crate::sound::SoundEvent::ClipboardUsed);
    Ok(())
}

pub(super) async fn prepare_window_and_wait_for_paste(
    app: &DesktopHost,
    _original: PasteTarget,
) -> Result<bool, String> {
    #[cfg(target_os = "windows")]
    {
        crate::windowing::clipboard_windows::on_main(app, |app| {
            crate::windowing::clipboard_windows::prepare_paste(&app)
        })
        .await?;
    }
    #[cfg(target_os = "macos")]
    let mut target = crate::windowing::prepare_clipboard_paste_target(app, _original)
        .map_err(|error| error.to_string())?;
    #[cfg(not(target_os = "macos"))]
    let restore_pinned_panel = crate::windowing::prepare_clipboard_window_for_paste(app)
        .map_err(|error| error.to_string())?;
    #[cfg(target_os = "macos")]
    {
        let restore_pinned_panel = target.restore_pinned_panel();
        let started = std::time::Instant::now();
        // Yield to AppKit before observing the panel's ordered-out key status.
        let wait_result: Result<(), String> = async {
            loop {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                if crate::windowing::clipboard_paste_target_ready(
                    app,
                    &mut target,
                    started.elapsed(),
                )
                .map_err(|error| error.to_string())?
                {
                    tracing::debug!(
                        event = "clipboard.paste.focus_ready",
                        target_pid = ?target.pid,
                        wait_ms = started.elapsed().as_millis() as u64,
                        "clipboard paste target ready"
                    );
                    break;
                }
                if started.elapsed() >= std::time::Duration::from_secs(1) {
                    if target.pid.is_none() {
                        return Err("no external paste target; content remains on clipboard".into());
                    }
                    return Err(
                        "paste target did not regain focus; content remains on clipboard".into(),
                    );
                }
            }
            Ok(())
        }
        .await;
        if let Err(error) = wait_result {
            if let Err(restore_error) =
                crate::windowing::restore_clipboard_window_after_paste(app, restore_pinned_panel)
            {
                tracing::warn!(%restore_error, "failed to restore pinned clipboard panel");
            }
            return Err(error);
        }
        Ok(restore_pinned_panel)
    }
    #[cfg(target_os = "windows")]
    {
        let started = std::time::Instant::now();
        loop {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            if crate::windowing::clipboard_windows::target_ready(_original)?
                && crate::windowing::clipboard_windows::modifiers_released()
            {
                break;
            }
            if started.elapsed() >= std::time::Duration::from_secs(1) {
                return Err(
                    "paste target or modifiers did not settle; content remains on clipboard".into(),
                );
            }
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    tokio::time::sleep(std::time::Duration::from_millis(130)).await;
    #[cfg(not(target_os = "macos"))]
    Ok(restore_pinned_panel)
}

#[arcrelay_desktop_ipc::command]
pub async fn clipboard_paste_records(
    state: State<'_, DesktopState>,
    app: DesktopHost,
    ids: Vec<u64>,
    sequential: bool,
) -> Result<usize, String> {
    crate::presence_access::require_clipboard_access(&state)?;
    let _action = begin_clipboard_action()?;
    if ids.is_empty() {
        return Ok(0);
    }
    require_input_permission(&state, &app).await?;
    let target = capture_paste_target(&app)?;
    let first_kind = if sequential {
        Some(
            state
                .clipboard
                .prepare_record_as(
                    ids[0],
                    arcrelay_core::domain::clipboard::ClipboardPasteMode::Source,
                )
                .await
                .map_err(|error| error.to_string())?,
        )
    } else {
        let mut parts = Vec::with_capacity(ids.len());
        for id in &ids {
            parts.push(
                state
                    .clipboard
                    .text_content(*id)
                    .await
                    .map_err(|_| "combined paste supports text entries only".to_string())?,
            );
        }
        state
            .clipboard
            .set_text(&join_clipboard_text(parts))
            .await
            .map_err(|error| error.to_string())?;
        None
    };
    #[cfg(target_os = "macos")]
    let prepare_target = target.clone();
    #[cfg(not(target_os = "macos"))]
    let prepare_target = target;
    let restore_pinned_panel = prepare_window_and_wait_for_paste(&app, prepare_target).await?;
    let paste_result = if let Some(first_kind) = first_kind {
        async {
            for (index, id) in ids.iter().enumerate() {
                let kind = if index == 0 {
                    first_kind
                } else {
                    state
                        .clipboard
                        .prepare_record_as(
                            *id,
                            arcrelay_core::domain::clipboard::ClipboardPasteMode::Source,
                        )
                        .await
                        .map_err(|error| error.to_string())?
                };
                ensure_paste_target_unchanged(&app, &target)?;
                state
                    .clipboard
                    .paste_prepared(kind)
                    .await
                    .map_err(|error| error.to_string())?;
                if index + 1 < ids.len() {
                    // Let the target consume the current clipboard payload before replacing it.
                    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                }
            }
            Ok(())
        }
        .await
    } else {
        state
            .clipboard
            .paste_prepared(ClipboardContentKind::Text)
            .await
            .map_err(|error| error.to_string())
    };
    let restore_result =
        crate::windowing::restore_clipboard_window_after_paste(&app, restore_pinned_panel)
            .map_err(|error| error.to_string());
    if let Err(error) = paste_result {
        if let Err(restore_error) = restore_result {
            tracing::warn!(%restore_error, "failed to restore pinned clipboard panel");
        }
        return Err(error);
    }
    restore_result?;
    crate::sound::play(crate::sound::SoundEvent::ClipboardUsed);
    Ok(ids.len())
}

pub(super) fn ensure_paste_target_unchanged(
    _app: &DesktopHost,
    _target: &PasteTarget,
) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let original = _target
            .as_ref()
            .ok_or_else(|| "no external paste target; content remains on clipboard".to_string())?;
        let current =
            crate::windowing::clipboard_paste_recipient(_app).map_err(|error| error.to_string())?;
        if current.as_ref().map(|app| app.processIdentifier()) != Some(original.processIdentifier())
        {
            return Err("paste target changed; content remains on clipboard".into());
        }
    }
    #[cfg(target_os = "windows")]
    if !crate::windowing::clipboard_windows::target_ready(*_target)? {
        return Err("paste target did not regain focus; content remains on clipboard".into());
    }
    Ok(())
}

fn join_clipboard_text(parts: Vec<String>) -> String {
    parts.join("\n")
}

#[arcrelay_desktop_ipc::command]
pub async fn clipboard_start_continuous_paste(
    state: State<'_, DesktopState>,
    app: DesktopHost,
    items: Vec<ContinuousPasteItemInput>,
) -> Result<ContinuousPasteProgress, String> {
    crate::presence_access::require_clipboard_access(&state)?;
    if items.is_empty() {
        return Err("select at least one clipboard entry".to_string());
    }
    require_input_permission(&state, &app).await?;
    let fallback_shortcut = state.settings.snapshot().clipboard_shortcut;
    let trigger_shortcut = crate::continuous_paste_trigger::start(app.clone(), &fallback_shortcut);
    {
        let mut queue = continuous_paste_queue()
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        queue.items = items;
        queue.index = 0;
        queue.in_flight = false;
        queue.trigger_shortcut = trigger_shortcut;
    }
    if let Err(error) = crate::windowing::hide_clipboard_window(&app) {
        clipboard_stop_continuous_paste(app.clone()).await;
        return Err(error.to_string());
    }
    let progress = continuous_paste_progress();
    if let Err(error) = crate::windowing::show_continuous_paste_hud(&app, &progress) {
        clipboard_stop_continuous_paste(app.clone()).await;
        return Err(error.to_string());
    }
    Ok(progress)
}

pub async fn clipboard_stop_continuous_paste(app: DesktopHost) -> ContinuousPasteProgress {
    crate::continuous_paste_trigger::stop();
    let mut queue = continuous_paste_queue()
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    queue.items.clear();
    queue.index = 0;
    queue.in_flight = false;
    queue.trigger_shortcut.clear();
    let progress = ContinuousPasteProgress {
        current: 0,
        total: 0,
        active: false,
        next_preview: None,
        trigger_shortcut: String::new(),
    };
    drop(queue);
    if let Err(error) = crate::windowing::hide_continuous_paste_hud(&app) {
        tracing::warn!(%error, "Failed to hide continuous paste HUD");
    }
    progress
}

pub fn clipboard_continuous_paste_active() -> bool {
    let queue = continuous_paste_queue()
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    queue.index < queue.items.len()
}

fn continuous_paste_progress() -> ContinuousPasteProgress {
    let queue = continuous_paste_queue()
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    ContinuousPasteProgress {
        current: queue.index,
        total: queue.items.len(),
        active: queue.index < queue.items.len(),
        next_preview: queue
            .items
            .get(queue.index)
            .map(|item| item.preview.chars().take(160).collect()),
        trigger_shortcut: queue.trigger_shortcut.clone(),
    }
}

pub async fn paste_next_continuous_record(
    app: DesktopHost,
) -> Result<Option<ContinuousPasteProgress>, String> {
    let id = {
        let mut queue = continuous_paste_queue()
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if queue.in_flight {
            return Ok(None);
        }
        let id = queue.items.get(queue.index).map(|item| item.id);
        queue.in_flight = id.is_some();
        id
    };
    let Some(id) = id else {
        return Ok(None);
    };

    let state = app.state::<DesktopState>();
    if let Err(error) = paste_clipboard_record(
        &state,
        &app,
        id,
        arcrelay_core::domain::clipboard::ClipboardPasteMode::Source,
    )
    .await
    {
        continuous_paste_queue()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .in_flight = false;
        return Err(error);
    }

    let progress = {
        let mut queue = continuous_paste_queue()
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        queue.index = queue.index.saturating_add(1).min(queue.items.len());
        queue.in_flight = false;
        let progress = ContinuousPasteProgress {
            current: queue.index,
            total: queue.items.len(),
            active: queue.index < queue.items.len(),
            next_preview: queue
                .items
                .get(queue.index)
                .map(|item| item.preview.chars().take(160).collect()),
            trigger_shortcut: queue.trigger_shortcut.clone(),
        };
        if !progress.active {
            queue.items.clear();
            queue.index = 0;
            queue.trigger_shortcut.clear();
        }
        progress
    };
    if let Err(error) = crate::windowing::update_continuous_paste_hud(&app, &progress) {
        tracing::warn!(%error, "Failed to update continuous paste HUD");
    }
    if !progress.active {
        crate::continuous_paste_trigger::stop();
        crate::windowing::schedule_continuous_paste_hud_hide(app.clone());
    }
    Ok(Some(progress))
}

pub(super) async fn require_input_permission(
    state: &DesktopState,
    app: &DesktopHost,
) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let permission = state.clipboard.input_permission_state();
        state.set_input_permission(permission, app);
        if permission == InputPermissionState::Granted {
            return Ok(());
        }
        crate::windowing::ensure_permission_guide_window(app).map_err(|error| error.to_string())?;
        Err("accessibility permission is required for this operation".to_string())
    }

    #[cfg(not(target_os = "macos"))]
    {
        let _ = (state, app);
        Ok(())
    }
}

#[arcrelay_desktop_ipc::command]
pub async fn clipboard_delete_record(
    state: State<'_, DesktopState>,
    id: u64,
) -> Result<(), String> {
    crate::presence_access::require_clipboard_access(&state)?;
    state
        .clipboard
        .delete(id)
        .await
        .map_err(|error| error.to_string())
}

#[arcrelay_desktop_ipc::command]
pub async fn clipboard_delete_records(
    state: State<'_, DesktopState>,
    ids: Vec<u64>,
) -> Result<usize, String> {
    crate::presence_access::require_clipboard_access(&state)?;
    let mut deleted = 0;
    for id in ids {
        state
            .clipboard
            .delete(id)
            .await
            .map_err(|error| error.to_string())?;
        deleted += 1;
    }
    Ok(deleted)
}

#[arcrelay_desktop_ipc::command]
pub async fn clipboard_set_favorite(
    state: State<'_, DesktopState>,
    id: u64,
    favorite: bool,
) -> Result<(), String> {
    crate::presence_access::require_clipboard_access(&state)?;
    state
        .clipboard
        .set_favorite(id, favorite)
        .await
        .map_err(|error| error.to_string())
}

#[arcrelay_desktop_ipc::command]
pub async fn clipboard_labels(
    state: State<'_, DesktopState>,
) -> Result<Vec<ClipboardLabel>, String> {
    crate::presence_access::require_clipboard_access(&state)?;
    state
        .clipboard
        .labels()
        .await
        .map_err(|error| error.to_string())
}

#[arcrelay_desktop_ipc::command]
pub async fn clipboard_create_label(
    state: State<'_, DesktopState>,
    name: String,
    color: String,
) -> Result<ClipboardLabel, String> {
    crate::presence_access::require_clipboard_access(&state)?;
    state
        .clipboard
        .create_label(&name, &color)
        .await
        .map_err(|error| error.to_string())
}

#[arcrelay_desktop_ipc::command]
pub async fn clipboard_update_label(
    state: State<'_, DesktopState>,
    label_id: String,
    name: String,
    color: String,
) -> Result<(), String> {
    crate::presence_access::require_clipboard_access(&state)?;
    state
        .clipboard
        .update_label(&label_id, &name, &color)
        .await
        .map_err(|error| error.to_string())
}

#[arcrelay_desktop_ipc::command]
pub async fn clipboard_delete_label(
    state: State<'_, DesktopState>,
    label_id: String,
) -> Result<(), String> {
    crate::presence_access::require_clipboard_access(&state)?;
    state
        .clipboard
        .delete_label(&label_id)
        .await
        .map_err(|error| error.to_string())
}

#[arcrelay_desktop_ipc::command]
pub async fn clipboard_set_labels(
    state: State<'_, DesktopState>,
    id: u64,
    label_ids: Vec<String>,
) -> Result<(), String> {
    crate::presence_access::require_clipboard_access(&state)?;
    state
        .clipboard
        .set_labels(id, label_ids)
        .await
        .map_err(|error| error.to_string())
}

#[arcrelay_desktop_ipc::command]
pub async fn clipboard_set_label_membership(
    state: State<'_, DesktopState>,
    id: u64,
    label_id: String,
    attached: bool,
) -> Result<(), String> {
    crate::presence_access::require_clipboard_access(&state)?;
    state
        .clipboard
        .set_label_membership(id, &label_id, attached)
        .await
        .map_err(|error| error.to_string())
}

#[arcrelay_desktop_ipc::command]
pub fn set_clipboard_context_menu_open(open: bool) {
    crate::windowing::set_clipboard_context_menu_open(open);
}

#[arcrelay_desktop_ipc::command]
pub async fn set_clipboard_window_editing(
    app: DesktopHost,
    window: crate::native_ui::NativeWindow,
    state: State<'_, DesktopState>,
    editing: bool,
) -> Result<u64, String> {
    crate::presence_access::require_clipboard_access(&state)?;
    require_clipboard_surface(&window)?;
    #[cfg(target_os = "windows")]
    return crate::windowing::clipboard_windows::on_main(&app, move |app| {
        crate::windowing::clipboard_windows::set_editing(&app, editing)
    })
    .await;
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (app, editing);
        Ok(0)
    }
}

#[arcrelay_desktop_ipc::command]
pub fn set_clipboard_navigation_ready(
    window: crate::native_ui::NativeWindow,
    state: State<'_, DesktopState>,
    ready: bool,
) -> Result<u64, String> {
    crate::presence_access::require_clipboard_access(&state)?;
    require_clipboard_surface(&window)?;
    #[cfg(target_os = "windows")]
    return Ok(crate::windowing::clipboard_windows::navigation_ready(ready));
    #[cfg(not(target_os = "windows"))]
    {
        let _ = ready;
        Ok(0)
    }
}

#[arcrelay_desktop_ipc::command]
pub fn activate_clipboard_navigation(
    window: crate::native_ui::NativeWindow,
    state: State<'_, DesktopState>,
) -> Result<u64, String> {
    crate::presence_access::require_clipboard_access(&state)?;
    require_clipboard_surface(&window)?;
    #[cfg(target_os = "windows")]
    return Ok(crate::windowing::clipboard_windows::activate());
    #[cfg(not(target_os = "windows"))]
    Ok(0)
}

fn require_clipboard_surface(window: &crate::native_ui::NativeWindow) -> Result<(), String> {
    if window.label() != crate::windowing::CLIPBOARD_WINDOW_LABEL {
        return Err("clipboard navigation is restricted to the clipboard window".into());
    }
    Ok(())
}

#[arcrelay_desktop_ipc::command]
pub async fn clipboard_edit_text(
    state: State<'_, DesktopState>,
    id: u64,
    content: String,
) -> Result<(), String> {
    crate::presence_access::require_clipboard_access(&state)?;
    state
        .clipboard
        .edit_text(id, content.trim_end())
        .await
        .map_err(|error| error.to_string())
}

#[arcrelay_desktop_ipc::command]
pub async fn clipboard_text_content(
    state: State<'_, DesktopState>,
    id: u64,
) -> Result<String, String> {
    crate::presence_access::require_clipboard_access(&state)?;
    state
        .clipboard
        .text_content(id)
        .await
        .map_err(|error| error.to_string())
}

#[arcrelay_desktop_ipc::command]
pub async fn clipboard_merge_devices(
    state: State<'_, DesktopState>,
) -> Result<crate::clipboard_sync::ClipboardMergeSummary, String> {
    crate::presence_access::require_clipboard_access(&state)?;
    state.clipboard_sync.merge_all().await
}

#[arcrelay_desktop_ipc::command]
pub async fn clipboard_send_files(
    state: State<'_, DesktopState>,
    id: u64,
    peer_id: String,
) -> Result<String, String> {
    if !crate::product::is_suite() {
        return Err("nearby file transfer requires ArcRelay".into());
    }
    crate::presence_access::require_clipboard_access(&state)?;
    let paths = state
        .clipboard
        .file_paths(id)
        .await
        .map_err(|error| error.to_string())?;
    state
        .transfer()
        .await?
        .clone()
        .send_files(
            peer_id,
            paths.into_iter().map(std::path::PathBuf::from).collect(),
        )
        .await
        .map_err(|error| error.to_string())
}

#[arcrelay_desktop_ipc::command]
pub async fn clipboard_clear_history(state: State<'_, DesktopState>) -> Result<(), String> {
    crate::presence_access::require_clipboard_access(&state)?;
    state
        .clipboard
        .clear_history()
        .await
        .map_err(|error| error.to_string())
}

#[arcrelay_desktop_ipc::command]
pub async fn hide_clipboard_window(app: DesktopHost) -> Result<(), String> {
    crate::windowing::hide_clipboard_window(&app).map_err(|error| error.to_string())
}

#[arcrelay_desktop_ipc::command]
pub async fn get_clipboard_window_pinned() -> bool {
    crate::windowing::clipboard_window_pinned()
}

#[arcrelay_desktop_ipc::command]
pub async fn set_clipboard_window_pinned(app: DesktopHost, pinned: bool) -> Result<(), String> {
    crate::windowing::set_clipboard_window_pinned(&app, pinned).map_err(|error| error.to_string())
}

#[arcrelay_desktop_ipc::command]
pub async fn start_clipboard_window_drag(app: DesktopHost) -> Result<(), String> {
    crate::windowing::start_clipboard_window_drag(&app).map_err(|error| error.to_string())
}

#[arcrelay_desktop_ipc::command]
pub async fn clipboard_text_segments(
    state: State<'_, DesktopState>,
    id: u64,
) -> Result<arcrelay_core::domain::text_slices::TextSliceModel, String> {
    crate::presence_access::require_clipboard_access(&state)?;
    let generation = state.text_selection.generation();
    let text = state
        .clipboard
        .text_content(id)
        .await
        .map_err(|error| error.to_string())?;
    let service = state.text_selection.clone();
    crate::application_runtime::spawn_blocking(move || {
        service.model(id, &text, generation).as_ref().clone()
    })
    .await
    .map_err(|error| error.to_string())
}
#[arcrelay_desktop_ipc::command]
pub async fn clipboard_join_segments(
    state: State<'_, DesktopState>,
    id: u64,
    version: String,
    ids: Vec<String>,
) -> Result<String, crate::ipc::IpcError> {
    use crate::ipc::IntoIpcError as _;

    crate::presence_access::require_clipboard_access(&state)
        .map_err(crate::ipc::IntoIpcError::into_ipc_error)?;
    let text = state
        .clipboard
        .text_content(id)
        .await
        .map_err(crate::ipc::IntoIpcError::into_ipc_error)?;
    state
        .text_selection
        .join(id, &version, &text, &ids)
        .map_err(|error| error.into_ipc_error())
}

#[cfg(test)]
mod tests {
    use super::{clipboard_file_names_from_record, join_clipboard_text};
    use arcrelay_core::domain::clipboard::{ClipboardExportRecord, ClipboardPayload};

    fn file_record(payload: ClipboardPayload, sensitive: bool) -> ClipboardExportRecord {
        ClipboardExportRecord {
            id: 1,
            content_hash: "test".into(),
            sensitive,
            payload,
        }
    }

    #[test]
    fn file_preview_preserves_complete_names_and_order_without_accessing_files() {
        let names = vec![
            "报告,终稿.apk",
            "report.zip",
            "报告,终稿.apk",
            "长名称-v1.0.16.apk",
        ];
        let paths = names
            .iter()
            .map(|name| {
                std::path::Path::new("private-directory-that-does-not-exist")
                    .join(name)
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert_eq!(
            clipboard_file_names_from_record(file_record(ClipboardPayload::Files(paths), false))
                .unwrap(),
            names
        );
    }

    #[test]
    fn file_preview_rejects_sensitive_and_non_file_records() {
        assert!(clipboard_file_names_from_record(file_record(
            ClipboardPayload::Files(vec!["private-name.apk".into()]),
            true
        ))
        .is_err());
        assert!(clipboard_file_names_from_record(file_record(
            ClipboardPayload::Text("private text".into()),
            false
        ))
        .is_err());
        assert!(clipboard_file_names_from_record(file_record(
            ClipboardPayload::Files(vec![]),
            false
        ))
        .unwrap()
        .is_empty());
    }

    #[test]
    fn combined_paste_joins_in_order_with_one_newline_separator() {
        let joined = join_clipboard_text(vec![
            "first".to_string(),
            "  second\n".to_string(),
            "third".to_string(),
        ]);

        assert_eq!(joined, "first\n  second\n\nthird");
    }
}

#[cfg(test)]
include!(concat!(env!("OUT_DIR"), "/src_commands_clipboard_ipc.rs"));

#[arcrelay_desktop_ipc::command]
pub async fn get_clipboard_retention_days(state: State<'_, DesktopState>) -> Result<u32, String> {
    state
        .clipboard
        .policy()
        .await
        .map(|policy| policy.retention_days)
        .map_err(|e| e.to_string())
}

#[arcrelay_desktop_ipc::command]
pub async fn set_clipboard_retention_days(
    state: State<'_, DesktopState>,
    days: u32,
) -> Result<u32, String> {
    if days > 3650 {
        return Err("clipboard retention must be between 0 and 3650 days".into());
    }
    let mut policy = state.clipboard.policy().await.map_err(|e| e.to_string())?;
    policy.retention_days = days;
    state
        .clipboard
        .update_policy(policy)
        .await
        .map_err(|e| e.to_string())?;
    Ok(days)
}

#[arcrelay_desktop_ipc::command]
pub async fn get_clipboard_sensitive_settings(
    state: State<'_, DesktopState>,
) -> Result<ClipboardSensitiveSettings, String> {
    state
        .clipboard
        .sensitive_settings()
        .await
        .map_err(|e| e.to_string())
}

#[arcrelay_desktop_ipc::command]
pub async fn set_clipboard_sensitive_settings(
    state: State<'_, DesktopState>,
    settings: ClipboardSensitiveSettings,
) -> Result<ClipboardSensitiveSettings, String> {
    state
        .clipboard
        .update_sensitive_settings(settings)
        .await
        .map_err(|e| e.to_string())?;
    state
        .clipboard
        .sensitive_settings()
        .await
        .map_err(|e| e.to_string())
}

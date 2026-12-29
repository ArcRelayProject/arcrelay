mod collection_view;
mod collections;
#[cfg(all(test, feature = "headless"))]
mod contract_tests;
mod icons;
mod layout;
mod model;
mod side;
mod view;

pub use view::view;

use crate::{Host, Preview as Rendered};
use model::{
    Action, Application, Cursor, Drag, Filter, Item, Kind, Label, LabelDialog, Menu, MenuEntry,
    MenuPage, Ocr, Page, Peer, Preview, PreviewMenu, RowPreview, Shortcut, Timeline,
};
use rune::{Key, KeyEvent, Tx};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

const PAGE: usize = 60;
const SEARCH_KEY: &str = "clipboard-search";
const LIST_KEY: &str = "clipboard-list";
const SEARCH_WAKE: rune::WakeKey = rune::WakeKey::new(1);
const SEARCH_DEBOUNCE: Duration = Duration::from_millis(125);

#[derive(Debug)]
enum Request {
    History(u64, Option<Cursor>),
    Application,
    Pins(u64, String),
    MenuPins(u64, String),
    MenuSync(bool),
    Settings,
    Labels(u64),
    Pinned,
    SetPinned(bool),
    Peers,
    Timeline(u64, TimelineRequest, Option<(u64, f32)>),
    Row(u64, i64, Kind),
    Origins(u64),
    Preview(u64, Kind),
    Ocr(u64),
    DragPrepare(u64),
    DragStart(u64),
    Navigation,
    SearchFocus(u64),
    NavigationRelease(u64),
    OtherEditing,
    Collection(collections::Reply),
    Action(Completion),
    Ignore,
}

#[derive(Clone, Copy, Debug)]
enum TimelineRequest {
    Around,
    Refresh,
    Older,
    Newer,
}

#[derive(Debug)]
enum Completion {
    Reload,
    CopyAndHide,
    ClosePreview,
    Editor,
    LabelsSaved,
    LabelCreated,
    LabelDeleted(String),
    Paste {
        clear_selection: bool,
        close_preview: bool,
    },
    Continuous,
    DeleteSelected,
    ErrorOnly,
}

#[derive(Debug)]
struct SearchSnapshot {
    search: String,
    filter: Filter,
    label: Option<String>,
    items: Vec<Item>,
    cursor: Option<Cursor>,
    total: Option<u64>,
    revision: u64,
    selected: Option<u64>,
    multi: Vec<u64>,
    scroll: f32,
    keyboard_search: bool,
}

#[derive(Debug)]
struct Nearby {
    snapshot: SearchSnapshot,
    anchor: Cursor,
    newer: Option<Cursor>,
    older: Option<Cursor>,
    sort: String,
    updated: bool,
}

#[derive(Default)]
struct HistoryRefresh {
    entries: Vec<Item>,
    ids: HashSet<u64>,
    cursors: HashSet<Cursor>,
    total: Option<u64>,
    limit: usize,
}

#[derive(Default)]
pub struct State {
    pub host: Host,
    side: side::Side,
    requests: HashMap<u64, Request>,
    serial: u64,
    generation: u64,
    visible: bool,
    search: String,
    search_due: Option<Instant>,
    filter: Filter,
    label: Option<String>,
    items: Vec<Item>,
    app_pins: Vec<Item>,
    app_pin_ids: HashSet<u64>,
    menu_pin_ids: HashSet<u64>,
    origins: HashMap<u64, u64>,
    cursor: Option<Cursor>,
    total: Option<u64>,
    history_revision: u64,
    loading: bool,
    refresh_dirty: bool,
    history_refresh: Option<HistoryRefresh>,
    pending_move: Option<(u64, i32)>,
    interaction_until: Option<Instant>,
    last_target_query: Option<Instant>,
    last_time_refresh: Option<Instant>,
    target: Option<Application>,
    peers: Vec<Peer>,
    peers_revision: u64,
    selected: Option<u64>,
    multi: Vec<u64>,
    keyboard_search: bool,
    focus_search_pending: bool,
    focus_epoch: u64,
    focus_request: u64,
    editing_release_at: Option<Instant>,
    scroll: f32,
    layout: std::cell::OnceCell<layout::Layout>,
    viewport_height: f32,
    viewport_width: f32,
    scroll_request: Option<ScrollRequest>,
    scroll_epoch: u64,
    scale: f32,
    row_assets: HashMap<u64, RowPreview>,
    preview: Option<Preview>,
    preview_pixels: Option<Rendered>,
    html_epoch: u64,
    rendered_rows: HashMap<u64, Rendered>,
    rendering_rows: HashSet<u64>,
    editing_html: Option<u64>,
    pending_delete: bool,
    labeling: Option<LabelDialog>,
    labels: Vec<Label>,
    labels_revision: u64,
    labels_dirty: bool,
    label_menu: bool,
    label_menu_pinned: bool,
    label_menu_close: Option<Instant>,
    label_search: String,
    active_label: usize,
    menu: Option<Menu>,
    menu_host_open: bool,
    menu_host_pending: Option<bool>,
    menu_action_wait: Option<(u64, Action)>,
    nearby: Option<Nearby>,
    timeline_target: Option<u64>,
    pending_snapshot: Option<SearchSnapshot>,
    sort: String,
    language: String,
    theme: String,
    system_dark: bool,
    settings_revision: u64,
    auto_focus_search: Option<bool>,
    error: String,
    paste_error: String,
    notice: String,
    notice_until: Option<Instant>,
    pasting: bool,
    ocr_pasting: bool,
    pinned: bool,
    drag: Option<Drag>,
    drag_error: String,
    suppress_click_until: Option<Instant>,
    navigation_generation: u64,
    collection: collections::State,
    inputs: HashMap<String, rune::TextEdit>,
}

#[derive(Clone, Copy, Debug)]
enum ScrollRequest {
    Offset(f32),
    Reveal(u64),
    Center(u64),
    Page(i32),
}

impl State {
    pub fn shown(&mut self, payload: Value) {
        self.visible = true;
        self.last_time_refresh = Some(Instant::now());
        self.reset_session();
        self.side_preference(&payload["previewSize"]);
        self.keyboard_search = self.auto_search();
        if self.keyboard_search {
            self.queue_search_focus();
        }
        self.system_dark = payload["systemDark"].as_bool().unwrap_or(self.system_dark);
        if let Some(width) = payload["viewportWidth"]
            .as_f64()
            .filter(|width| *width > 0.0)
        {
            self.viewport_width = width as f32;
        }
        if let Some(height) = payload["viewportHeight"]
            .as_f64()
            .filter(|height| *height > 0.0)
        {
            self.viewport_height = height as f32;
        }
        if let Some(scale) = payload["scale"].as_f64().filter(|scale| *scale > 0.0) {
            self.scale = scale as f32;
        }
        self.request(Request::Settings, "get_app_settings", json!({}));
        self.query_labels();
        self.request(Request::Pinned, "get_clipboard_window_pinned", json!({}));
        if self.host.product == crate::Product::Suite {
            self.request(Request::Peers, "get_transfer_state", json!({}));
        }
        self.query_target();
        self.load(false, false);
    }

    pub fn hidden(&mut self) {
        self.visible = false;
        self.reset_session();
        self.requests
            .retain(|_, request| matches!(request, Request::DragPrepare(_) | Request::MenuSync(_)));
        self.navigation_generation = 0;
        if cfg!(target_os = "windows") {
            self.request(
                Request::Ignore,
                "set_clipboard_navigation_ready",
                json!({"ready": false}),
            );
        }
    }

    fn reset_session(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.menu_action_wait = None;
        self.close_menu();
        self.cancel_drag();
        self.search.clear();
        self.focus_request = self.focus_request.wrapping_add(1);
        self.focus_search_pending = false;
        self.editing_release_at = None;
        self.search_due = None;
        self.layout.take();
        self.filter = Filter::All;
        self.label = None;
        self.items.clear();
        self.app_pins.clear();
        self.app_pin_ids.clear();
        self.menu_pin_ids.clear();
        self.origins.clear();
        self.target = None;
        self.cursor = None;
        self.total = None;
        self.history_revision = 0;
        self.loading = false;
        self.history_refresh = None;
        self.pending_move = None;
        self.selected = None;
        self.multi.clear();
        self.nearby = None;
        self.timeline_target = None;
        self.pending_snapshot = None;
        self.row_assets.clear();
        self.rendered_rows.clear();
        self.rendering_rows.clear();
        self.close_preview();
        self.editing_html = None;
        self.pending_delete = false;
        self.labeling = None;
        self.label_menu = false;
        self.label_menu_pinned = false;
        self.label_menu_close = None;
        self.label_search.clear();
        self.labels.clear();
        self.labels_dirty = false;
        self.labels_revision = self.labels_revision.wrapping_add(1);
        self.error.clear();
        self.paste_error.clear();
        self.drag_error.clear();
        self.notice.clear();
        self.notice_until = None;
        self.pasting = false;
        self.ocr_pasting = false;
        self.refresh_dirty = false;
        self.interaction_until = None;
        self.collection.reset_session();
        self.inputs.clear();
        self.queue_scroll(ScrollRequest::Offset(0.0));
    }

    pub fn event(&mut self, name: &str, payload: Value) -> bool {
        match name {
            "clipboard-window-shown" => {
                if !self.visible {
                    self.shown(payload);
                }
            }
            "clipboard-window-hidden" => self.hidden(),
            #[cfg(target_os = "windows")]
            "native-order-out" | "native-order-front" => {
                self.order_side(name == "native-order-front");
                return false;
            }
            "close-requested" => self.host.hide(),
            "clipboard-changed" => {
                self.labels_dirty |= self.visible
                    && (self.label.is_some() || self.label_menu || self.labeling.is_some());
                if self.filter == Filter::Collections {
                    self.refresh_collections();
                } else {
                    if let Some(nearby) = &mut self.nearby {
                        nearby.updated = true;
                    }
                    self.refresh_dirty = true;
                }
            }
            "clipboard-ocr-changed" => {
                if !self.search.trim().is_empty() {
                    self.refresh_dirty = true;
                }
                if self
                    .preview
                    .as_ref()
                    .is_some_and(|p| Some(p.item.id) == payload.as_u64() && p.ocr_visible)
                {
                    self.fetch_ocr();
                }
            }
            "clipboard-window-pin-changed" => {
                if let Some(value) = payload.as_bool() {
                    self.pinned = value;
                }
            }
            "app-settings-changed" => self.settings(payload),
            "system-theme-changed" => {
                self.system_dark = payload.as_bool().unwrap_or(self.system_dark);
                self.invalidate_html();
            }
            "clipboard-continuous-paste-error" => {
                self.paste_error = payload.as_str().unwrap_or_default().to_owned();
            }
            "native-drag" => self.native_drag_ready(payload),
            "clipboard-drag-ended" => {
                let token = payload["token"].as_str();
                if token.is_some() && self.drag.as_ref().and_then(|d| d.token.as_deref()) == token {
                    self.drag = None;
                    self.suppress_click();
                    if payload["outcome"] == "failed" {
                        self.drag_error = payload["error"]
                            .as_str()
                            .unwrap_or_else(|| self.tr("拖放失败", "Drag failed"))
                            .to_owned();
                    }
                }
            }
            "clipboard-navigation-key" => {
                let key: Shortcut = parsed(payload);
                if self.visible && key.generation == self.navigation_generation {
                    self.handle_shortcut(key, None, false);
                }
            }
            "clipboard-navigation-paused" => {
                self.navigation_generation = 0;
                self.focus_request = self.focus_request.wrapping_add(1);
                self.focus_search_pending = false;
                self.keyboard_search = false;
                self.close_menu();
            }
            "transfer-state" if self.host.product == crate::Product::Suite => {
                self.transfer_state(payload);
                return self.menu.is_some();
            }
            "tick" if self.visible => return self.tick(),
            _ => return false,
        }
        true
    }

    pub fn poll(&mut self, _: f64, tx: &mut Tx) -> bool {
        if !self.visible {
            return false;
        }
        let now = Instant::now();
        let changed = self.apply_search(now) | self.expire_notices(now);
        #[cfg(target_os = "macos")]
        let changed = self.sync_side_direction() || changed;
        if let Some(delay) = [self.search_due, self.notice_until, self.label_menu_close]
            .into_iter()
            .flatten()
            .min()
            .and_then(|due| due.checked_duration_since(now))
        {
            tx.wake_after_key(SEARCH_WAKE, delay);
        }
        changed
    }

    fn apply_search(&mut self, now: Instant) -> bool {
        if self.search_due.is_some_and(|due| now >= due) {
            self.search_due = None;
            if self.filter != Filter::Collections {
                self.load(false, false);
                return true;
            }
        }
        false
    }

    fn expire_notices(&mut self, now: Instant) -> bool {
        let mut changed = false;
        if self.notice_until.is_some_and(|due| now >= due) {
            self.notice.clear();
            self.notice_until = None;
            changed = true;
        }
        if self.label_menu_close.is_some_and(|due| now >= due) {
            self.label_menu = false;
            self.label_menu_close = None;
            changed = true;
        }
        changed
    }

    fn tick(&mut self) -> bool {
        let mut changed = self.check_side_bounds();
        let now = Instant::now();
        if self.editing_release_at.is_some_and(|due| now >= due) {
            self.editing_release_at = None;
            if !self.keyboard_search {
                self.request(
                    Request::NavigationRelease(self.focus_request),
                    "set_clipboard_window_editing",
                    json!({"editing": false}),
                );
            }
        }
        changed |= self.apply_search(now);
        changed |= self.expire_notices(now);
        if self.labels_dirty {
            self.query_labels();
        }
        if self.refresh_dirty && self.search_due.is_none() && !self.loading && !self.interacting() {
            self.refresh_dirty = false;
            changed = true;
            if self.filter == Filter::Collections {
                self.refresh_collections();
            } else {
                self.load(false, true);
            }
        }
        if self
            .last_target_query
            .is_none_or(|last| now.duration_since(last) >= Duration::from_millis(750))
            && !self.interacting()
        {
            self.query_target();
        }
        self.collection_tick();
        if self
            .last_time_refresh
            .is_none_or(|last| now.duration_since(last) >= Duration::from_secs(60))
        {
            self.last_time_refresh = Some(now);
            changed |= !self.items.is_empty() || !self.app_pins.is_empty();
        }
        changed || self.filter == Filter::Collections || self.collection.capture.is_some()
    }

    fn interacting(&self) -> bool {
        self.pasting
            || self.drag_busy()
            || self.menu.is_some()
            || self.preview.is_some()
            || self.labeling.is_some()
            || self.collection.draft.is_some()
            || self.collection.capture.is_some()
            || self
                .interaction_until
                .is_some_and(|until| Instant::now() < until)
    }

    fn dark(&self) -> bool {
        self.theme == "dark"
            || ((self.theme == "system" || self.theme.is_empty()) && self.system_dark)
    }

    fn tr<'a>(&self, zh: &'a str, en: &'a str) -> &'a str {
        if self
            .language
            .get(..2)
            .is_none_or(|language| language.eq_ignore_ascii_case("zh"))
        {
            return zh;
        }
        translations()
            .get(
                self.language
                    .get(..2)
                    .unwrap_or_default()
                    .to_ascii_lowercase()
                    .as_str(),
            )
            .and_then(|catalog| catalog.get(zh))
            .map(String::as_str)
            .unwrap_or(en)
    }

    fn settings(&mut self, value: Value) {
        let revision = value["revision"].as_u64().unwrap_or_default();
        if revision < self.settings_revision {
            return;
        }
        self.settings_revision = revision;
        let dark_before = self.dark();
        self.theme = value["theme"].as_str().unwrap_or("system").to_owned();
        self.language = value["language"].as_str().unwrap_or("system").to_owned();
        if self.language == "system" {
            self.language = sys_locale::get_locale().unwrap_or_else(|| "en".into());
        }
        self.auto_focus_search = value["clipboardAutoFocusSearch"].as_bool();
        let sort = value["clipboardSortBy"].as_str().unwrap_or("updatedAt");
        if self.sort != sort {
            // The initial history request already uses the host's current sort order.
            // Only a later change invalidates the active cursor and requires a reload.
            let changed = !self.sort.is_empty();
            self.sort = sort.to_owned();
            if changed
                && self.visible
                && self.nearby.is_none()
                && self.filter != Filter::Collections
            {
                self.load(false, true);
            }
        }
        if self.dark() != dark_before {
            self.invalidate_html();
        }
    }

    fn query_target(&mut self) {
        if !self
            .requests
            .values()
            .any(|r| matches!(r, Request::Application))
        {
            self.last_target_query = Some(Instant::now());
            self.request(
                Request::Application,
                "clipboard_target_application",
                json!({}),
            );
        }
    }

    fn request(&mut self, request: Request, command: &str, args: Value) {
        // A late host reply from a retired panel must not resolve a request
        // in the next panel, whose local state starts from scratch.
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT_REQUEST: AtomicU64 = AtomicU64::new(1);
        let id = NEXT_REQUEST.fetch_add(1, Ordering::Relaxed);
        self.requests.insert(id, request);
        self.host.call(id.to_string(), command, args);
    }

    fn action(&mut self, command: &str, args: Value, completion: Completion) {
        self.request(Request::Action(completion), command, args);
    }

    fn load(&mut self, append: bool, preserve: bool) {
        if !self.visible || self.filter == Filter::Collections || self.search_due.is_some() {
            return;
        }
        if self.drag_busy() || self.collection.capture.is_some() {
            self.refresh_dirty = true;
            return;
        }
        if self.nearby.is_some() {
            if !append {
                self.load_timeline(TimelineRequest::Refresh, None);
            }
            return;
        }
        if append && (self.loading || self.cursor.is_none()) {
            return;
        }
        if !append {
            self.generation = self.generation.wrapping_add(1);
            self.pending_move = None;
            self.history_refresh = preserve.then(|| HistoryRefresh {
                limit: self.items.len(),
                ..HistoryRefresh::default()
            });
            if !preserve {
                self.queue_scroll(ScrollRequest::Offset(0.0));
                self.selected = None;
                self.multi.clear();
                self.layout.take();
                self.app_pins.clear();
                self.app_pin_ids.clear();
                self.items.clear();
                self.cursor = None;
                self.total = None;
                self.error.clear();
            }
        }
        self.loading = true;
        self.request_history(if append { self.cursor } else { None });
        if !append {
            self.query_pins();
        }
    }

    fn request_history(&mut self, cursor: Option<Cursor>) {
        self.request(Request::History(self.generation, cursor), "clipboard_history", json!({
            "search": self.search, "kind": self.filter.kind(), "favoriteOnly": self.filter == Filter::Favorites,
            "labelIds": self.label.iter().collect::<Vec<_>>(), "cursor": cursor, "limit": PAGE
        }));
    }

    fn query_pins(&mut self) {
        if self.search_due.is_none()
            && self.filter == Filter::All
            && self.nearby.is_none()
            && let Some(target) = self.target.clone()
        {
            self.request(Request::Pins(self.generation, target.id.clone()), "clipboard_app_pins", json!({
                "appId": target.id, "search": self.search, "labelIds": self.label.iter().collect::<Vec<_>>()
            }));
        }
    }

    fn refresh_origins(&mut self) {
        let ids: Vec<_> = self
            .rows()
            .into_iter()
            .take(500)
            .map(|item| item.id)
            .collect();
        if !ids.is_empty() {
            self.request(
                Request::Origins(self.generation),
                "clipboard_edit_origins",
                json!({ "ids": ids }),
            );
        }
    }

    fn history_loaded(&mut self, mut page: Page, requested: Option<Cursor>) {
        if page.next_cursor == requested || page.entries.is_empty() {
            page.next_cursor = None;
        }
        let preserve = self.history_refresh.is_some();
        if let Some(mut refresh) = self.history_refresh.take() {
            refresh.total = page.total_count.or(refresh.total);
            refresh.entries.extend(
                page.entries
                    .drain(..)
                    .filter(|item| refresh.ids.insert(item.id)),
            );
            page.next_cursor = page
                .next_cursor
                .filter(|cursor| refresh.cursors.insert(*cursor));
            if refresh.entries.len() < refresh.limit
                && let Some(next) = page.next_cursor
            {
                self.history_refresh = Some(refresh);
                self.request_history(Some(next));
                return;
            }
            page.entries = refresh.entries;
            page.total_count = refresh.total;
        }
        self.loading = false;
        if self.drag_busy()
            || self.menu.is_some()
            || self.collection.capture.is_some()
            || (preserve && self.interacting())
        {
            self.refresh_dirty = true;
            self.pending_move = None;
            return;
        }
        let anchor = preserve.then(|| self.visible_anchor()).flatten();
        self.cursor = page.next_cursor;
        self.total = page.total_count.or(self.total);
        self.history_revision = page.revision;
        self.layout.take();
        if preserve || requested.is_none() {
            self.items.clear();
        }
        let mut seen: HashSet<_> = self.items.iter().map(|item| item.id).collect();
        self.items
            .extend(page.entries.into_iter().filter(|item| seen.insert(item.id)));
        self.error.clear();
        self.restore_anchor(anchor);
        self.reconcile_selection();
        self.complete_pending_move();
        self.refresh_origins();
        self.prefetch();
        if cfg!(target_os = "windows") && self.navigation_generation == 0 {
            self.request(
                Request::Navigation,
                "set_clipboard_navigation_ready",
                json!({ "ready": true }),
            );
        }
    }

    fn history_failed(&mut self, error: String) {
        self.loading = false;
        self.history_refresh = None;
        self.pending_snapshot = None;
        self.pending_move = None;
        if self.items.is_empty() {
            self.error = error;
        } else {
            self.notice = error;
            self.notice_until = Some(Instant::now() + Duration::from_secs(4));
        }
    }

    fn transfer_state(&mut self, value: Value) {
        let revision = value["revision"].as_u64().unwrap_or_default();
        if revision >= self.peers_revision
            && let Ok(peers) = serde_json::from_value(value["peers"].clone())
        {
            self.peers_revision = revision;
            self.peers = peers;
        }
    }

    fn query_labels(&mut self) {
        self.labels_dirty = false;
        self.labels_revision = self.labels_revision.wrapping_add(1);
        self.request(
            Request::Labels(self.labels_revision),
            "clipboard_labels",
            json!({}),
        );
    }

    fn labels_loaded(&mut self, labels: Vec<Label>) {
        let contains = |id: &str| labels.iter().any(|label| label.id == id);
        if let Some(dialog) = &mut self.labeling {
            dialog.selected.retain(|id| contains(id));
        }
        let missing = self.label.as_deref().is_some_and(|id| !contains(id));
        self.labels = labels;
        if missing {
            self.filter_label(None);
        } else {
            self.active_label = self.active_label.min(
                (self.matching_labels().len() + usize::from(self.label_search.trim().is_empty()))
                    .saturating_sub(1),
            );
        }
    }

    fn reconcile_selection(&mut self) {
        let rows = self.rows();
        let first = rows.first().map(|item| item.id);
        let ids: HashSet<_> = rows.iter().map(|item| item.id).collect();
        self.multi.retain(|id| ids.contains(id));
        if self.multi.is_empty() && self.selected.is_none_or(|id| !ids.contains(&id)) {
            self.selected = first;
        }
        self.follow_selection();
    }

    fn rows(&self) -> Vec<&Item> {
        if self.filter != Filter::All || self.nearby.is_some() || self.app_pins.is_empty() {
            return self.items.iter().collect();
        }
        let mut seen = HashSet::new();
        self.app_pins
            .iter()
            .chain(&self.items)
            .filter(|item| seen.insert(item.id))
            .collect()
    }

    fn record(&self, id: u64) -> Option<&Item> {
        self.items
            .iter()
            .chain(&self.app_pins)
            .find(|item| item.id == id)
    }

    fn query(&mut self, query: String) {
        if query == self.search {
            return;
        }
        self.abandon_navigation();
        self.clear_selection();
        self.search = query;
        self.search_due = Some(Instant::now() + SEARCH_DEBOUNCE);
    }

    fn abandon_navigation(&mut self) {
        self.close_preview();
        self.generation = self.generation.wrapping_add(1);
        self.layout.take();
        self.nearby = None;
        self.timeline_target = None;
        self.pending_snapshot = None;
        self.pending_move = None;
        self.history_refresh = None;
        self.loading = false;
    }

    fn set_filter(&mut self, filter: Filter) {
        if self.filter == filter {
            return;
        }
        self.abandon_navigation();
        self.search_due = None;
        self.layout.take();
        self.filter = filter;
        self.app_pins.clear();
        self.items.clear();
        self.selected = None;
        self.multi.clear();
        if filter == Filter::Collections {
            self.label = None;
            self.label_menu = false;
            self.refresh_collections();
            self.collection_pins();
        } else {
            self.load(false, false);
        }
    }

    fn filter_label(&mut self, label: Option<String>) {
        self.abandon_navigation();
        self.search_due = None;
        self.label = label;
        self.label_menu = false;
        self.label_menu_pinned = false;
        self.label_menu_close = None;
        self.load(false, false);
    }

    fn defer_refresh(&mut self) {
        self.interaction_until = Some(Instant::now() + Duration::from_millis(450));
    }

    fn select(&mut self, id: u64, force_multi: bool) {
        if self.click_suppressed() {
            return;
        }
        self.defer_refresh();
        self.pending_move = None;
        self.search_focus(false);
        if cfg!(target_os = "windows")
            && self.navigation_generation == 0
            && !self.requests.values().any(|request| {
                matches!(request, Request::Navigation | Request::NavigationRelease(_))
            })
        {
            self.request(
                Request::Navigation,
                "activate_clipboard_navigation",
                json!({}),
            );
        }
        if force_multi || !self.multi.is_empty() {
            toggle(&mut self.multi, id);
            self.selected = self.multi.is_empty().then_some(id);
        } else {
            self.selected = Some(id);
        }
        self.follow_selection();
    }

    fn follow_selection(&mut self) {
        if let Some(preview) = &self.preview {
            match self.selected {
                Some(id) if preview.item.id != id => self.open_preview(id),
                None => self.close_preview(),
                _ => {}
            }
        }
    }

    fn clear_selection(&mut self) {
        let first = self
            .rows()
            .into_iter()
            .find(|item| self.multi.contains(&item.id))
            .map(|item| item.id);
        self.multi.clear();
        self.selected = first
            .or(self.selected)
            .or_else(|| self.rows().first().map(|item| item.id));
    }

    #[cfg(all(test, feature = "headless"))]
    pub(crate) fn capture_multi_selection(&mut self) {
        let ids = self
            .rows()
            .into_iter()
            .skip(1)
            .take(2)
            .map(|v| v.id)
            .collect::<Vec<_>>();
        for id in ids {
            self.select(id, true);
        }
        assert!(!self.multi.is_empty());
    }

    fn select_all(&mut self) {
        let mut seen: HashSet<_> = self.multi.iter().copied().collect();
        let ids: Vec<_> = self
            .rows()
            .into_iter()
            .filter_map(|item| seen.insert(item.id).then_some(item.id))
            .collect();
        self.multi.extend(ids);
        self.selected = None;
    }

    fn auto_search(&self) -> bool {
        !cfg!(target_os = "windows") && self.auto_focus_search.unwrap_or(true)
    }

    fn queue_search_focus(&mut self) {
        self.focus_search_pending = true;
        self.focus_epoch = self.focus_epoch.wrapping_add(1);
    }

    fn focus_search(&mut self, tx: Option<&mut Tx>, select: bool) {
        if cfg!(target_os = "windows") && !self.keyboard_search {
            self.focus_request = self.focus_request.wrapping_add(1);
            self.request(
                Request::SearchFocus(self.focus_request),
                "set_clipboard_window_editing",
                json!({"editing": true}),
            );
        } else {
            self.search_focus(true);
            if let Some(tx) = tx {
                tx.focus(SEARCH_KEY, true);
                if select {
                    tx.select_all_text(SEARCH_KEY);
                }
            } else {
                self.queue_search_focus();
            }
        }
    }

    fn input_focus(&mut self, search: bool, focused: bool) {
        if search {
            if focused {
                self.editing_release_at = None;
                self.search_focus(true);
            } else if cfg!(target_os = "windows") && self.keyboard_search {
                self.keyboard_search = false;
                self.editing_release_at = Some(Instant::now() + Duration::from_millis(80));
            }
        } else if cfg!(target_os = "windows") {
            if focused {
                self.keyboard_search = false;
                self.editing_release_at = None;
                self.request(
                    Request::OtherEditing,
                    "set_clipboard_window_editing",
                    json!({ "editing": true }),
                );
            } else {
                self.editing_release_at = Some(Instant::now() + Duration::from_millis(80));
            }
        }
    }

    fn search_focus(&mut self, focused: bool) {
        if self.keyboard_search != focused {
            if !focused {
                self.focus_request = self.focus_request.wrapping_add(1);
            }
            self.keyboard_search = focused;
            if cfg!(target_os = "windows") {
                let request = if focused {
                    Request::SearchFocus(self.focus_request)
                } else {
                    Request::NavigationRelease(self.focus_request)
                };
                self.request(
                    request,
                    "set_clipboard_window_editing",
                    json!({ "editing": focused }),
                );
            }
        }
    }

    fn move_selection(&mut self, delta: i32) {
        let rows = self.rows();
        let current = self
            .selected
            .and_then(|selected| rows.iter().position(|item| item.id == selected));
        let index = current.map_or(0, |i| (i as i32 + delta).max(0) as usize);
        let id = rows.get(index).or_else(|| rows.last()).map(|row| row.id);
        let at_end = current.is_some_and(|current| {
            (delta > 0 && current + 1 == rows.len()) || (delta < 0 && current == 0)
        });
        let more = self
            .nearby
            .as_ref()
            .map_or(delta > 0 && self.cursor.is_some(), |nearby| {
                if delta > 0 {
                    nearby.older.is_some()
                } else {
                    nearby.newer.is_some()
                }
            });
        let near_bottom = rows.len().saturating_sub(index) <= 4;
        let near_top = index <= 3;
        self.pending_move = id
            .filter(|_| at_end && more && self.search_due.is_none())
            .map(|id| (id, delta));
        if let Some(id) = id {
            self.multi.clear();
            self.selected = Some(id);
            self.follow_selection();
            self.defer_refresh();
            self.queue_scroll(ScrollRequest::Reveal(id));
        }
        if near_bottom {
            self.load_older();
        }
        if near_top && delta < 0 && self.nearby.is_some() {
            self.load_timeline(TimelineRequest::Newer, None);
        }
    }

    fn complete_pending_move(&mut self) {
        let Some((id, delta)) = self.pending_move.take() else {
            return;
        };
        if self.selected != Some(id) {
            return;
        }
        let rows = self.rows();
        let next = rows
            .iter()
            .position(|item| item.id == id)
            .and_then(|index| index.checked_add_signed(delta as isize))
            .and_then(|index| rows.get(index))
            .map(|item| item.id);
        if let Some(next) = next {
            self.selected = Some(next);
            self.follow_selection();
            self.queue_scroll(ScrollRequest::Reveal(next));
        }
    }

    fn queue_scroll(&mut self, request: ScrollRequest) {
        self.scroll_epoch = self.scroll_epoch.wrapping_add(1);
        self.scroll_request = Some(request);
        if let ScrollRequest::Offset(offset) = request {
            self.scroll = offset;
        }
    }

    fn list_width(&self) -> f32 {
        if self.viewport_width > 0.0 {
            self.viewport_width
        } else {
            540.0
        }
    }

    fn list_height(&self) -> f32 {
        if self.viewport_height > 0.0 {
            self.viewport_height
        } else {
            650.0
        }
    }

    fn row_height(&self, item: &Item) -> f32 {
        let content = if item.sensitive {
            if item.kind == Kind::Image {
                104.0
            } else {
                58.0
            }
        } else {
            match item.kind {
                Kind::Image => 104.0,
                Kind::Html => 90.0,
                Kind::Files => match item.item_count {
                    0 => 55.0,
                    1 => 70.0,
                    2 => 95.0,
                    _ => 121.0,
                },
                Kind::Text if code_like(&item.preview) => 72.0,
                Kind::Text => {
                    let usable = (self.list_width() - 66.0).max(150.0);
                    let approximate: f32 = item
                        .preview
                        .chars()
                        .map(|ch| if ch.is_ascii() { 7.0 } else { 14.0 })
                        .sum();
                    if approximate > usable {
                        59.0
                    } else {
                        layout::SINGLE_LINE_HEIGHT
                    }
                }
            }
        };
        content + layout::CARD_FRAME_HEIGHT + layout::CARD_GAP
    }

    fn viewport_changed(&mut self, width: f32, height: f32, scale: f32, system_dark: bool) -> bool {
        if self.viewport_width == width
            && self.viewport_height == height
            && self.scale == scale
            && self.system_dark == system_dark
        {
            return false;
        }
        let rerender =
            (self.list_width() - width).abs() >= 0.5 || (self.scale - scale).abs() > 0.05;
        if self.list_width() != width {
            self.layout.take();
        }
        let dark = self.dark();
        self.viewport_width = width;
        self.viewport_height = height;
        self.scale = scale;
        self.system_dark = system_dark;
        if rerender || self.dark() != dark {
            self.invalidate_html();
        }
        self.prefetch();
        true
    }

    // Rune can move an existing scroll layer without committing a new view.
    // Rebuild only when mounted cards, number shortcuts, or paging change.
    fn scrolled(&mut self, offset: f32) -> bool {
        let previous = self.scroll;
        self.scroll = offset.max(0.);
        let height = self.list_height();
        let span = height.max(320.);
        let layout = self.layout();
        let end = layout.top(layout.len()) - layout::CARD_GAP;
        let ranks = layout.quick(previous, height) != layout.quick(self.scroll, height);
        let moved = layout.mounted(previous, height) != layout.mounted(self.scroll, height);
        if ranks || moved || layout.buffered(previous, span) != layout.buffered(self.scroll, span) {
            self.prefetch();
        }
        let loading = self.loading;
        if self.scroll + height * 1.75 >= end {
            self.load_older();
        }
        if self.scroll < height * 0.75 && self.nearby.is_some() {
            self.load_timeline(TimelineRequest::Newer, None);
        }
        ranks || moved || loading != self.loading
    }

    fn quick_ids(&self) -> Vec<u64> {
        let layout = self.layout();
        layout
            .quick(self.scroll, self.list_height())
            .map(|i| layout.item(self, i).id)
            .collect()
    }

    fn prefetch(&mut self) {
        let span = self.list_height().max(320.);
        let layout = self.layout();
        let ids: Vec<_> = layout
            .buffered(self.scroll, span)
            .filter_map(|i| {
                let item = layout.item(self, i);
                (!item.sensitive && item.kind != Kind::Text).then_some((
                    item.id,
                    item.updated_at_ms,
                    item.kind,
                ))
            })
            .collect();
        for (id, revision, kind) in ids {
            if self
                .row_assets
                .get(&id)
                .is_some_and(|cached| cached.revision == revision)
            {
                continue;
            }
            self.row_assets.insert(
                id,
                RowPreview {
                    revision,
                    ..RowPreview::default()
                },
            );
            self.rendered_rows.remove(&id);
            self.rendering_rows.remove(&id);
            let command = match kind {
                Kind::Html => "clipboard_html_preview",
                Kind::Image => "clipboard_thumbnail",
                Kind::Files => "clipboard_file_names",
                Kind::Text => continue,
            };
            self.request(
                Request::Row(id, revision, kind),
                command,
                json!({ "id": id }),
            );
        }
        self.prefetch_html();
        self.trim_row_assets();
    }

    fn trim_row_assets(&mut self) {
        // Leave room for reversing direction without keeping a bitmap for
        // every history entry. Visible and overscan rows take priority.
        const CACHE_BYTES: u64 = 12 * 1024 * 1024;
        let cost = |frame: &Rendered| {
            let (width, height) = frame.pixels.size();
            u64::from(width) * u64::from(height) * 4
        };
        let Some(layout) = self.layout.get() else {
            return;
        };
        let span = self.list_height().max(320.);
        let bytes = self
            .row_assets
            .values()
            .map(|row| {
                row.image.as_ref().map_or(0, cost)
                    + row.html.as_ref().map_or(0, |html| html.len() as u64)
            })
            .sum::<u64>()
            + self.rendered_rows.values().map(cost).sum::<u64>();
        let range = if bytes > CACHE_BYTES {
            layout.buffered(self.scroll, span)
        } else {
            layout.retained(self.scroll, span)
        };
        let keep = |id: &u64| layout.index(*id).is_some_and(|i| range.contains(&i));
        self.row_assets.retain(|id, _| keep(id));
        self.rendered_rows.retain(|id, _| keep(id));
        self.rendering_rows.retain(keep);
    }

    fn visible_anchor(&self) -> Option<(u64, f32)> {
        let layout = self.layout();
        let i = layout.first_at(self.scroll);
        if layout.top(layout.len()) <= self.scroll || i >= layout.len() {
            return None;
        }
        Some((layout.item(self, i).id, layout.top(i) - self.scroll))
    }

    fn row_start(&self, id: u64) -> Option<f32> {
        let layout = self.layout();
        layout.index(id).map(|index| layout.top(index))
    }

    fn restore_anchor(&mut self, anchor: Option<(u64, f32)>) {
        if let Some((id, offset)) = anchor
            && let Some(top) = self.row_start(id)
        {
            self.queue_scroll(ScrollRequest::Offset((top - offset).max(0.0)));
        }
    }

    fn load_older(&mut self) {
        if self.nearby.is_some() {
            self.load_timeline(TimelineRequest::Older, None);
        } else {
            self.load(true, true);
        }
    }

    fn snapshot(&self) -> SearchSnapshot {
        SearchSnapshot {
            search: self.search.clone(),
            filter: self.filter,
            label: self.label.clone(),
            items: self.items.clone(),
            cursor: self.cursor,
            total: self.total,
            revision: self.history_revision,
            selected: self.selected,
            multi: self.multi.clone(),
            scroll: self.scroll,
            keyboard_search: self.keyboard_search,
        }
    }

    fn load_timeline(&mut self, mode: TimelineRequest, target: Option<u64>) {
        if self.drag_busy() || self.search_due.is_some() {
            return;
        }
        let anchor = self.visible_anchor();
        let (sort, position) = match mode {
            TimelineRequest::Around => {
                let Some(id) = target else {
                    return;
                };
                if self.nearby.is_none() {
                    self.pending_snapshot = Some(self.snapshot());
                }
                (self.sort.clone(), json!({"type": "around", "id": id}))
            }
            _ => {
                let Some(nearby) = &self.nearby else {
                    return;
                };
                if self.loading {
                    return;
                }
                let position = match mode {
                    TimelineRequest::Refresh => {
                        json!({"type": "around", "id": anchor.map_or(nearby.anchor.id, |(id, _)| id)})
                    }
                    TimelineRequest::Older if nearby.older.is_some() => {
                        json!({"type": "older", "cursor": nearby.older})
                    }
                    TimelineRequest::Newer if nearby.newer.is_some() => {
                        json!({"type": "newer", "cursor": nearby.newer})
                    }
                    _ => return,
                };
                (nearby.sort.clone(), position)
            }
        };
        self.generation = self.generation.wrapping_add(1);
        self.history_refresh = None;
        self.loading = true;
        self.error.clear();
        self.request(Request::Timeline(self.generation, mode, anchor), "clipboard_timeline",
            json!({"position": position, "sortBy": if sort.is_empty() { "updatedAt" } else { &sort }, "limit": if matches!(mode, TimelineRequest::Around | TimelineRequest::Refresh) { 30 } else { PAGE }}));
    }

    fn timeline_loaded(
        &mut self,
        mode: TimelineRequest,
        page: Option<Timeline>,
        viewport: Option<(u64, f32)>,
    ) {
        self.loading = false;
        if self.drag_busy() {
            self.refresh_dirty = true;
            self.pending_move = None;
            self.pending_snapshot = None;
            return;
        }
        let Some(page) = page else {
            if matches!(mode, TimelineRequest::Refresh) {
                self.return_to_search();
            } else {
                self.history_failed(
                    self.tr(
                        "这条记录已被删除或清理，无法查看附近记录。",
                        "This record is unavailable.",
                    )
                    .into(),
                );
            }
            return;
        };
        match mode {
            TimelineRequest::Around => {
                let Some(anchor) = page.anchor else {
                    self.history_failed(
                        self.tr(
                            "这条记录已被删除或清理，无法查看附近记录。",
                            "This record is unavailable.",
                        )
                        .into(),
                    );
                    return;
                };
                let snapshot = self
                    .pending_snapshot
                    .take()
                    .or_else(|| self.nearby.take().map(|n| n.snapshot));
                if let Some(snapshot) = snapshot {
                    self.nearby = Some(Nearby {
                        snapshot,
                        sort: self.sort.clone(),
                        anchor,
                        newer: page.newer_cursor,
                        older: page.older_cursor,
                        updated: self.refresh_dirty,
                    });
                }
                self.search.clear();
                self.inputs.remove(SEARCH_KEY);
                self.filter = Filter::All;
                self.label = None;
                self.multi.clear();
                self.layout.take();
                self.items = page.entries;
                self.selected = Some(anchor.id);
                self.timeline_target = Some(anchor.id);
                self.keyboard_search = false;
                self.queue_scroll(ScrollRequest::Center(anchor.id));
            }
            TimelineRequest::Refresh => {
                let Some(anchor) = page.anchor else {
                    self.return_to_search();
                    return;
                };
                self.layout.take();
                self.items = page.entries;
                if let Some(nearby) = &mut self.nearby {
                    nearby.newer = page.newer_cursor;
                    nearby.older = page.older_cursor;
                    nearby.updated = self.refresh_dirty;
                }
                if self.selected.is_none_or(|id| self.row_start(id).is_none()) {
                    self.selected = Some(anchor.id);
                }
                self.restore_anchor(viewport);
            }
            TimelineRequest::Newer | TimelineRequest::Older => {
                let newer = matches!(mode, TimelineRequest::Newer);
                let viewport = self.visible_anchor();
                let mut seen: HashSet<_> = self.items.iter().map(|item| item.id).collect();
                let added: Vec<_> = page
                    .entries
                    .into_iter()
                    .filter(|item| seen.insert(item.id))
                    .collect();
                self.layout.take();
                if newer {
                    let mut entries = added;
                    entries.append(&mut self.items);
                    self.items = entries;
                } else {
                    self.items.extend(added);
                }
                if let Some(nearby) = &mut self.nearby {
                    if newer {
                        nearby.newer = page
                            .newer_cursor
                            .filter(|cursor| Some(*cursor) != nearby.newer);
                    } else {
                        nearby.older = page
                            .older_cursor
                            .filter(|cursor| Some(*cursor) != nearby.older);
                    }
                    nearby.updated |= self.history_revision != page.revision;
                }
                self.restore_anchor(viewport);
            }
        }
        self.history_revision = page.revision;
        self.total = Some(page.total_count);
        self.reconcile_selection();
        self.complete_pending_move();
        self.prefetch();
        self.refresh_origins();
    }

    fn return_to_search(&mut self) {
        let Some(nearby) = self.nearby.take() else {
            return;
        };
        self.generation = self.generation.wrapping_add(1);
        self.loading = false;
        let previous = nearby.snapshot;
        self.timeline_target = None;
        self.search = previous.search;
        self.inputs.remove(SEARCH_KEY);
        self.filter = previous.filter;
        self.label = previous.label;
        self.layout.take();
        self.items = previous.items;
        self.cursor = previous.cursor;
        self.total = previous.total;
        self.history_revision = previous.revision;
        self.selected = previous.selected;
        self.multi = previous.multi;
        self.keyboard_search = previous.keyboard_search;
        if previous.keyboard_search {
            self.queue_search_focus();
        }
        self.queue_scroll(ScrollRequest::Offset(previous.scroll));
        self.prefetch();
        self.query_pins();
        self.refresh_dirty = true;
    }

    fn open_preview(&mut self, id: u64) {
        let Some(item) = self.record(id).cloned() else {
            return;
        };
        self.serial = self.serial.wrapping_add(1);
        let serial = self.serial;
        self.paste_error.clear();
        self.preview_pixels = None;
        let kind = item.kind;
        let sensitive = item.sensitive;
        self.inputs.remove("clipboard-preview-source");
        if self.preview.is_none() && !self.quick_ids().contains(&id) {
            self.queue_scroll(ScrollRequest::Reveal(id));
        }
        self.selected = Some(id);
        self.discard_preview_document();
        self.preview = Some(Preview::new(item, serial));
        self.follow_side();
        if sensitive {
            return;
        }
        let command = match kind {
            Kind::Text | Kind::Html => "clipboard_text_preview",
            Kind::Image => "clipboard_image_preview",
            Kind::Files => "clipboard_file_names",
        };
        self.request(
            Request::Preview(serial, kind),
            command,
            json!({"id": id, "format": null}),
        );
        if kind == Kind::Image {
            if let Some(preview) = &mut self.preview {
                preview.ocr_visible = true;
            }
            self.fetch_ocr();
        }
    }

    fn discard_preview_document(&self) {
        if self.preview.is_some()
            && let Some(queue) = &self.host.previews
        {
            queue(crate::Paint::DropDetail);
        }
    }

    fn close_preview(&mut self) {
        self.discard_preview_document();
        self.drop_side();
        self.preview = None;
        self.preview_pixels = None;
        self.inputs.remove("clipboard-preview-source");
    }

    fn clear_preview_selection(&mut self) {
        if let Some(preview) = &mut self.preview {
            preview.selection.clear();
            preview.selection_region = None;
        }
        self.preview_pixels = None;
        self.inputs.remove("clipboard-preview-source");
    }

    fn close_preview_menu(&mut self) {
        if let Some(preview) = &mut self.preview {
            preview.menu = None;
        }
    }

    fn choose_preview_option(&mut self, index: usize) {
        let Some(preview) = &mut self.preview else {
            return;
        };
        let Some((menu, _)) = preview.menu.take() else {
            return;
        };
        let Some(&choice) = preview.choices(menu).get(index) else {
            return;
        };
        match menu {
            PreviewMenu::Format if choice == "source" => {
                let source = !preview.source_mode;
                self.preview_source(source);
            }
            PreviewMenu::Format => self.preview_format(choice),
            PreviewMenu::Drag => preview.drag_mode = choice,
            PreviewMenu::Image => {
                view::image_tool(preview, choice);
                preview.menu = Some((menu, index));
            }
        }
    }

    fn preview_menu_key(&mut self, key: &str, repeat: bool) -> bool {
        let Some(preview) = &mut self.preview else {
            return false;
        };
        let Some((menu, active)) = preview.menu else {
            return false;
        };
        let n = preview.choices(menu).len();
        match key {
            "ArrowLeft" if menu == PreviewMenu::Image => {
                preview.menu = Some((menu, (active + n - 1) % n))
            }
            "ArrowRight" if menu == PreviewMenu::Image => {
                preview.menu = Some((menu, (active + 1) % n))
            }
            "ArrowUp" => preview.menu = Some((menu, (active + n - 1) % n)),
            "ArrowDown" => preview.menu = Some((menu, (active + 1) % n)),
            "Enter" | " " if !repeat => self.choose_preview_option(active),
            "Escape" => self.close_preview_menu(),
            _ => {}
        }
        true
    }

    fn preview_source(&mut self, source: bool) {
        let Some(preview) = &mut self.preview else {
            return;
        };
        if preview.loading || preview.source_mode == source {
            return;
        }
        self.serial = self.serial.wrapping_add(1);
        preview.serial = self.serial;
        preview.source_mode = source;
        self.clear_preview_selection();
        self.render_preview();
    }

    fn preview_format(&mut self, format: &str) {
        let Some(preview) = &mut self.preview else {
            return;
        };
        if preview.loading {
            return;
        }
        if preview
            .text
            .as_ref()
            .is_some_and(|text| text.format == format)
        {
            self.preview_source(false);
            return;
        }
        preview.source_mode = false;
        self.serial = self.serial.wrapping_add(1);
        let serial = self.serial;
        let id = preview.item.id;
        let kind = preview.item.kind;
        preview.serial = serial;
        preview.loading = true;
        preview.error.clear();
        self.paste_error.clear();
        self.clear_preview_selection();
        self.request(
            Request::Preview(serial, kind),
            "clipboard_text_preview",
            json!({"id": id, "format": format}),
        );
    }

    fn fetch_ocr(&mut self) {
        let Some(preview) = &mut self.preview else {
            return;
        };
        let serial = preview.serial;
        if self
            .requests
            .values()
            .any(|request| matches!(request, Request::Ocr(id) if *id == serial))
        {
            return;
        }
        preview.ocr_error = false;
        let id = preview.item.id;
        self.request(
            Request::Ocr(serial),
            "clipboard_image_ocr",
            json!({ "id": id }),
        );
    }

    fn render_row(&mut self, id: u64, revision: i64, html: String) {
        if !self.rendering_rows.insert(id) {
            return;
        }
        self.host.render_html(
            self.html_row_tag(id, revision),
            html,
            self.html_width(false),
            70,
            self.dark(),
            self.scale.max(1.0),
        );
    }

    fn html_width(&self, dialog: bool) -> u32 {
        if dialog {
            let width = self
                .side
                .placement
                .map_or_else(|| view::dialog_width(self), |place| place.frame[2]);
            return (width - 2. * view::text_inset(width) - 2.).max(100.) as u32;
        }
        (self.list_width().max(280.) - 50.).max(100.) as u32
    }

    fn html_preview_tag(&self, serial: u64) -> String {
        format!(
            "preview:{serial}:{}:{}",
            self.html_epoch,
            self.html_width(true)
        )
    }

    fn html_row_tag(&self, id: u64, revision: i64) -> String {
        format!("row:{id}:{revision}:{}", self.html_epoch)
    }

    fn render_preview(&self) {
        if let Some(preview) = &self.preview
            && !preview.source_mode
            && !preview.loading
            && let Some(html) = preview
                .text
                .as_ref()
                .filter(|text| !text.render_limited)
                .and_then(|value| value.safe_html.clone())
        {
            self.host.render_html(
                self.html_preview_tag(preview.serial),
                html,
                self.html_width(true),
                1800,
                self.dark(),
                self.scale.max(1.0),
            );
        }
    }

    fn invalidate_html(&mut self) {
        self.html_epoch = self.html_epoch.wrapping_add(1);
        self.rendered_rows.clear();
        self.rendering_rows.clear();
        self.preview_pixels = None;
        if let Some(preview) = &mut self.preview {
            preview.selection_region = None;
            if !preview.source_mode
                && preview
                    .text
                    .as_ref()
                    .is_some_and(|text| !text.render_limited && text.safe_html.is_some())
            {
                preview.selection.clear();
            }
        }
        self.prefetch_html();
        self.render_preview();
    }

    fn prefetch_html(&mut self) {
        let rows: Vec<_> = self
            .quick_ids()
            .into_iter()
            .filter_map(|id| {
                if self.rendered_rows.contains_key(&id) || self.rendering_rows.contains(&id) {
                    return None;
                }
                let row = self.row_assets.get(&id)?;
                Some((id, row.revision, row.html.clone()?))
            })
            .collect();
        for (id, revision, html) in rows {
            self.render_row(id, revision, html);
        }
    }

    pub fn rendered(&mut self, tag: String, result: Result<crate::Preview, String>) {
        if !self.visible {
            return;
        }
        let mut fields = tag.split(':');
        match (fields.next(), fields.next()) {
            (Some("thumb"), Some(id)) => {
                if let Ok(id) = id.parse::<u64>()
                    && let Some(row) = self.row_assets.get_mut(&id)
                    && fields
                        .next()
                        .and_then(|revision| revision.parse::<i64>().ok())
                        == Some(row.revision)
                {
                    row.image = result.ok();
                    self.trim_row_assets();
                }
            }
            (Some("row"), Some(id)) => {
                let Ok(id) = id.parse::<u64>() else {
                    return;
                };
                if let Some(row) = self.row_assets.get(&id)
                    && tag == self.html_row_tag(id, row.revision)
                {
                    self.rendering_rows.remove(&id);
                    if let Ok(pixels) = result {
                        self.rendered_rows.insert(id, pixels);
                        self.trim_row_assets();
                    }
                }
            }
            (Some("preview"), _) => {
                if self.preview.as_ref().is_some_and(|preview| {
                    !preview.source_mode
                        && !preview.loading
                        && tag == self.html_preview_tag(preview.serial)
                }) && let Some(preview) = &mut self.preview
                {
                    preview.selection = result
                        .as_ref()
                        .ok()
                        .and_then(|pixels| pixels.selection.clone())
                        .unwrap_or_default();
                    self.preview_pixels = result.ok();
                }
            }
            _ => {}
        }
    }

    fn edit(&mut self, id: u64, confirmed: bool) {
        let Some(item) = self.record(id) else {
            return;
        };
        if !item.available || item.kind == Kind::Files {
            self.error = self
                .tr("此条目暂不支持编辑。", "This item cannot be edited.")
                .into();
            return;
        }
        let plain_copy = item.kind == Kind::Html;
        if plain_copy && !confirmed {
            self.close_preview();
            self.editing_html = Some(id);
        } else {
            self.action(
                "clipboard_editor_open",
                json!({ "id": id, "plainCopy": plain_copy }),
                Completion::Editor,
            );
        }
    }

    fn paste_item(&mut self, id: u64, mode: &str) {
        if self.pasting || self.drag_busy() || self.click_suppressed() {
            return;
        }
        let Some(item) = self.record(id) else {
            return;
        };
        if !item.available {
            return;
        }
        if item.kind == Kind::Files && mode == "plain_text" {
            self.paste_error = self
                .tr(
                    "文件条目不能粘贴为文本",
                    "File items cannot be pasted as text.",
                )
                .into();
            return;
        }
        let close_preview = item.kind == Kind::Files || item.kind.is_text();
        self.ocr_pasting = item.kind == Kind::Image && mode == "plain_text";
        self.pasting = true;
        self.paste_error.clear();
        self.action(
            "clipboard_paste_record_as",
            json!({ "id": id, "mode": mode }),
            Completion::Paste {
                clear_selection: false,
                close_preview,
            },
        );
    }

    fn paste_selected(&mut self, plain: bool) {
        if self.multi.is_empty() {
            if let Some(id) = self.selected {
                self.paste_item(id, if plain { "plain_text" } else { "source" });
            }
            return;
        }
        if self.pasting || self.drag_busy() {
            return;
        }
        let (available, combined) = self.multi_availability();
        if !available {
            self.paste_error = self
                .tr(
                    "多选粘贴仅支持可用的文本和图片",
                    "Multi-item paste supports available text and images.",
                )
                .into();
            return;
        }
        self.pasting = true;
        self.paste_error.clear();
        self.action(
            "clipboard_paste_records",
            json!({ "ids": self.multi, "sequential": !combined }),
            Completion::Paste {
                clear_selection: true,
                close_preview: false,
            },
        );
    }

    fn multi_availability(&self) -> (bool, bool) {
        let records: HashMap<_, _> = self
            .rows()
            .into_iter()
            .map(|item| (item.id, item))
            .collect();
        let available = !self.multi.is_empty()
            && self.multi.iter().all(|id| {
                records
                    .get(id)
                    .is_some_and(|item| item.available && item.kind != Kind::Files)
            });
        let combined = available && self.multi.iter().all(|id| records[id].kind.is_text());
        (available, combined)
    }

    fn continuous(&mut self) {
        if self.pasting || self.multi.is_empty() || self.drag_busy() {
            return;
        }
        let records: HashMap<_, _> = self
            .rows()
            .into_iter()
            .map(|item| (item.id, item))
            .collect();
        let items: Vec<_> = self
            .multi
            .iter()
            .filter_map(|id| records.get(id))
            .map(|item| json!({ "id": item.id, "preview": item.preview }))
            .collect();
        if items.len() != self.multi.len() {
            return;
        }
        self.pasting = true;
        self.paste_error.clear();
        self.action(
            "clipboard_start_continuous_paste",
            json!({ "items": items }),
            Completion::Continuous,
        );
    }

    fn paste_text(&mut self, content: String) {
        if self.pasting || self.drag_busy() || content.is_empty() {
            return;
        }
        self.pasting = true;
        self.paste_error.clear();
        self.action(
            "clipboard_paste_text",
            json!({ "content": content }),
            Completion::Paste {
                clear_selection: false,
                close_preview: true,
            },
        );
    }

    fn copy_text(&mut self, content: String) {
        if content.is_empty() {
            return;
        }
        self.action(
            "clipboard_copy_text",
            json!({ "content": content }),
            Completion::ClosePreview,
        );
    }

    fn delete_selected(&mut self) {
        if self.multi.is_empty() || self.pasting {
            return;
        }
        self.pending_delete = false;
        self.pasting = true;
        self.action(
            "clipboard_delete_records",
            json!({ "ids": self.multi }),
            Completion::DeleteSelected,
        );
    }

    fn favorite(&mut self, id: u64) {
        if let Some(item) = self.record(id) {
            self.action(
                "clipboard_set_favorite",
                json!({ "id": id, "favorite": !item.favorite }),
                Completion::Reload,
            );
        }
    }

    fn toggle_pinned(&mut self) {
        self.pinned = !self.pinned;
        self.request(
            Request::SetPinned(self.pinned),
            "set_clipboard_window_pinned",
            json!({"pinned": self.pinned}),
        );
    }

    fn open_labels(&mut self, item: Option<u64>) {
        let selected = item
            .and_then(|id| self.record(id))
            .map(|item| item.labels.iter().map(|label| label.id.clone()).collect())
            .unwrap_or_default();
        self.label_menu = false;
        self.label_menu_pinned = false;
        self.inputs.remove("clipboard-new-label");
        self.inputs.remove("clipboard-label-color");
        self.labeling = Some(LabelDialog {
            item,
            selected,
            name: String::new(),
            color: "#5B5FF0".into(),
            ..LabelDialog::default()
        });
        self.query_labels();
    }

    fn save_labels(&mut self) {
        let Some(dialog) = &self.labeling else {
            return;
        };
        if let Some(id) = dialog.item {
            self.action(
                "clipboard_set_labels",
                json!({ "id": id, "labelIds": dialog.selected }),
                Completion::LabelsSaved,
            );
        } else {
            self.labeling = None;
        }
    }

    fn create_label(&mut self) {
        let Some(dialog) = &self.labeling else {
            return;
        };
        if !dialog.name.trim().is_empty() {
            self.action(
                "clipboard_create_label",
                json!({ "name": dialog.name.trim(), "color": dialog.color }),
                Completion::LabelCreated,
            );
        }
    }

    fn open_label_menu(&mut self, pinned: bool) {
        self.label_menu_close = None;
        if self.label_menu && pinned && self.label_menu_pinned {
            self.label_menu_pinned = false;
            self.label_menu = false;
            return;
        }
        if !self.label_menu {
            self.label_search.clear();
            self.inputs.remove("clipboard-label-search");
            self.active_label = self
                .labels
                .iter()
                .position(|label| Some(&label.id) == self.label.as_ref())
                .map_or(0, |index| index + 1);
            self.query_labels();
        }
        self.label_menu = true;
        self.label_menu_pinned |= pinned;
    }

    fn matching_labels(&self) -> Vec<&Label> {
        let query = self.label_search.trim().to_lowercase();
        self.labels
            .iter()
            .filter(|label| label.name.to_lowercase().contains(&query))
            .collect()
    }

    fn open_menu(&mut self, id: u64, x: f32, y: f32) {
        if self.record(id).is_none() {
            return;
        }
        self.menu_action_wait = None;
        self.defer_refresh();
        self.selected = Some(id);
        self.search_focus(false);
        self.menu = Some(Menu {
            id,
            x,
            y,
            page: MenuPage::Root,
            active: 0,
            parent_active: 0,
        });
        self.menu_pin_ids = self.app_pin_ids.clone();
        self.sync_menu();
        self.query_labels();
        self.query_target();
        self.query_menu_pins(id);
        if self.host.product == crate::Product::Suite
            && self.record(id).is_some_and(|item| item.kind == Kind::Files)
        {
            self.request(Request::Peers, "get_transfer_state", json!({}));
        }
    }

    fn query_menu_pins(&mut self, id: u64) {
        if let Some(target) = self.target.clone() {
            self.request(
                Request::MenuPins(id, target.id.clone()),
                "clipboard_app_pins",
                json!({ "appId": target.id, "search": "", "labelIds": [] }),
            );
        }
    }

    fn close_menu(&mut self) {
        self.menu = None;
        self.sync_menu();
    }

    fn sync_menu(&mut self) {
        if self.menu_host_pending.is_some() {
            return;
        }
        let desired = self.menu.is_some();
        if desired != self.menu_host_open {
            self.menu_host_pending = Some(desired);
            self.request(
                Request::MenuSync(desired),
                "set_clipboard_context_menu_open",
                json!({ "open": desired }),
            );
        } else if !desired && let Some((id, action)) = self.menu_action_wait.take() {
            self.execute_menu_action(id, action);
        }
    }

    fn menu_back(&mut self) {
        if let Some(menu) = &mut self.menu {
            menu.page = MenuPage::Root;
            menu.active = menu.parent_active;
        }
    }

    fn menu_entries(&self, page: MenuPage, item: &Item) -> Vec<MenuEntry> {
        let action = MenuEntry::action;
        let paste = |label, mode, enabled| {
            MenuEntry::action(label, "", Action::Paste(mode)).enabled(enabled)
        };
        let separator = MenuEntry::separator;
        match page {
            MenuPage::Paste => {
                let mut entries = vec![
                    paste(
                        self.tr("原格式", "Original Format"),
                        "source",
                        item.available,
                    ),
                    paste(
                        if item.kind == Kind::Image {
                            self.tr("识别文字（OCR）", "Recognize Text (OCR)")
                        } else {
                            self.tr("纯文本", "Plain Text")
                        },
                        "plain_text",
                        item.available && item.kind != Kind::Files,
                    ),
                ];
                if item.kind.is_text() {
                    entries.extend([
                        separator(),
                        action(
                            self.tr("模拟键盘输入", "Type as Keystrokes"),
                            "",
                            Action::Type,
                        )
                        .enabled(item.available),
                    ]);
                }
                if item.kind == Kind::Image {
                    entries.extend([
                        separator(),
                        paste("JPG", "image_jpg", item.available),
                        paste("PNG", "image_png", item.available),
                    ]);
                }
                if item.kind == Kind::Html {
                    entries.push(paste(
                        self.tr("带格式文本", "Rich Text"),
                        "rich_text",
                        item.available,
                    ));
                }
                if matches!(item.text_syntax.as_str(), Some("json" | "yaml")) {
                    entries.extend([
                        separator(),
                        paste(
                            self.tr("压缩 JSON", "Compact JSON"),
                            "json_compact",
                            item.available,
                        ),
                        paste(
                            self.tr("格式化 JSON", "Formatted JSON"),
                            "json_formatted",
                            item.available,
                        ),
                    ]);
                    if item.text_syntax == "json" {
                        entries.push(paste("YAML", "yaml", item.available));
                    }
                }
                entries
            }
            MenuPage::Labels => {
                let mut entries: Vec<_> = self
                    .labels
                    .iter()
                    .map(|label| {
                        let attached = item.labels.iter().any(|current| current.id == label.id);
                        let mut entry = action(
                            label.name.as_str(),
                            "",
                            Action::SetLabel(label.id.clone(), !attached),
                        );
                        entry.checked = attached;
                        entry
                    })
                    .collect();
                if !entries.is_empty() {
                    entries.push(separator());
                }
                entries.push(action(
                    self.tr("新建或管理标签…", "New or Manage Labels…"),
                    "",
                    Action::ManageLabels,
                ));
                entries
            }
            MenuPage::Send => {
                let mut entries: Vec<_> = self
                    .peers
                    .iter()
                    .filter(|peer| peer.paired)
                    .map(|peer| action(peer.name.as_str(), "", Action::Send(peer.id.clone())))
                    .collect();
                if entries.is_empty() {
                    entries.push(
                        action(
                            self.tr("没有可用的附近设备", "No nearby devices"),
                            "",
                            Action::Delete,
                        )
                        .enabled(false),
                    );
                }
                entries
            }
            MenuPage::Root => {
                let mut entries = vec![
                    action(
                        self.tr("插入到当前应用", "Insert into Current App"),
                        "menu-insert",
                        Action::Paste("source"),
                    )
                    .enabled(item.available),
                    action(
                        self.tr("粘贴为", "Paste As"),
                        "",
                        Action::Submenu(MenuPage::Paste),
                    ),
                    action(
                        self.tr("复制到剪贴板", "Copy to Clipboard"),
                        "copy",
                        Action::Copy,
                    )
                    .enabled(item.available),
                ];
                if item.kind.is_text() {
                    entries.push(separator());
                    entries.push(
                        action(
                            self.tr("添加到集合…", "Add to Collection…"),
                            "collection",
                            Action::Collect,
                        )
                        .enabled(item.available),
                    );
                    entries.push(action(
                        self.tr("预览与选择…", "Preview and Select…"),
                        "",
                        Action::Preview,
                    ));
                }
                let edit = match item.kind {
                    Kind::Html => self.tr("编辑纯文本副本…", "Edit Plain Text Copy…"),
                    Kind::Image => self.tr("编辑图片…", "Edit Image…"),
                    Kind::Files => self.tr("文件暂不支持编辑", "Files Cannot Be Edited"),
                    Kind::Text => self.tr("编辑文本…", "Edit Text…"),
                };
                entries.push(
                    action(edit, "edit", Action::Edit)
                        .enabled(item.available && item.kind != Kind::Files),
                );
                if self.origins.contains_key(&item.id) {
                    entries.push(action(
                        self.tr("查看原记录", "View Original"),
                        "",
                        Action::Original,
                    ));
                }
                if !self.search.trim().is_empty() && self.search_due.is_none() && !self.loading {
                    entries.push(action(
                        self.tr("查看附近记录", "View Nearby Records"),
                        "",
                        Action::Nearby,
                    ));
                }
                let pin = self.target.as_ref().map_or_else(
                    || self.tr("在当前应用中置顶", "Pin in Current App").to_owned(),
                    |app| {
                        if self.menu_pin_ids.contains(&item.id) {
                            if self.tr("zh", "en") == "zh" {
                                format!("取消在 {} 中置顶", app.name)
                            } else {
                                format!("Unpin in {}", app.name)
                            }
                        } else if self.tr("zh", "en") == "zh" {
                            format!("在 {} 中置顶", app.name)
                        } else {
                            format!("Pin in {}", app.name)
                        }
                    },
                );
                entries.push(separator());
                entries.push(
                    MenuEntry::action(pin, "pin", Action::Pin).enabled(self.target.is_some()),
                );
                entries.push(action(
                    if item.favorite {
                        self.tr("取消收藏", "Remove Favorite")
                    } else {
                        self.tr("收藏", "Favorite")
                    },
                    "star",
                    Action::Favorite,
                ));
                entries.push(action(
                    self.tr("添加到标签", "Add to Label"),
                    "label",
                    Action::Submenu(MenuPage::Labels),
                ));
                if item.kind == Kind::Files && self.host.product == crate::Product::Suite {
                    entries.push(action(
                        self.tr("发送到", "Send To"),
                        "",
                        Action::Submenu(MenuPage::Send),
                    ));
                }
                entries.push(separator());
                let mut delete = action(
                    self.tr("删除记录", "Delete Record"),
                    "delete",
                    Action::Delete,
                );
                delete.destructive = true;
                entries.push(delete);
                entries
            }
        }
    }

    fn menu_action(&mut self, action: Action) {
        let Some(id) = self.menu.as_ref().map(|menu| menu.id) else {
            return;
        };
        if let Action::Submenu(page) = action {
            if let Some(menu) = &mut self.menu {
                menu.parent_active = menu.active;
                menu.page = page;
                menu.active = 0;
            }
            return;
        }
        self.menu_action_wait = Some((id, action));
        self.close_menu();
    }

    fn execute_menu_action(&mut self, id: u64, action: Action) {
        match action {
            Action::Submenu(_) => {}
            Action::Paste(mode) => self.paste_item(id, mode),
            Action::Type if !self.pasting => {
                self.pasting = true;
                self.paste_error.clear();
                self.action(
                    "clipboard_type_record_as_keys",
                    json!({"id": id}),
                    Completion::Paste {
                        clear_selection: false,
                        close_preview: false,
                    },
                );
            }
            Action::Type => {}
            Action::Copy => self.action(
                "clipboard_copy_record",
                json!({"id": id}),
                Completion::ErrorOnly,
            ),
            Action::Collect => self.capture_collection(vec![id], true),
            Action::Preview => self.open_preview(id),
            Action::Edit => self.edit(id, false),
            Action::Original => {
                if let Some(id) = self.origins.get(&id).copied() {
                    self.load_timeline(TimelineRequest::Around, Some(id));
                }
            }
            Action::Nearby => self.load_timeline(TimelineRequest::Around, Some(id)),
            Action::Pin => {
                if let Some(target) = &self.target {
                    self.action(
                        "clipboard_set_app_pin",
                        json!({
                            "id": id, "appId": target.id, "pinned": !self.menu_pin_ids.contains(&id)
                        }),
                        Completion::Reload,
                    );
                }
            }
            Action::Favorite => self.favorite(id),
            Action::ManageLabels => self.open_labels(Some(id)),
            Action::SetLabel(label, attached) => self.action(
                "clipboard_set_label_membership",
                json!({"id": id, "labelId": label, "attached": attached}),
                Completion::Reload,
            ),
            Action::Send(peer) => self.action(
                "clipboard_send_files",
                json!({"id": id, "peerId": peer}),
                Completion::ErrorOnly,
            ),
            Action::Delete => self.action(
                "clipboard_delete_record",
                json!({"id": id}),
                Completion::Reload,
            ),
        }
    }

    fn begin_drag(&mut self, id: u64, mode: &'static str, text: Option<String>, tx: &Tx) {
        if self.pasting || self.drag_busy() || !self.record(id).is_some_and(|item| item.available) {
            return;
        }
        let Some(gesture) = tx.active_app_drag() else {
            return;
        };
        self.serial = self.serial.wrapping_add(1);
        let serial = self.serial;
        let ids = if text.is_none() && self.preview.is_none() && self.multi.contains(&id) {
            self.multi.clone()
        } else {
            vec![id]
        };
        let selection = text.map(|text| json!({ "id": id, "text": text }));
        let args = json!({"ids": ids, "mode": mode, "selection": selection});
        self.drag_error.clear();
        self.drag = Some(Drag {
            serial,
            source_window: tx.window_key().map(str::to_owned),
            gesture: gesture.id(),
            token: None,
            item: None,
            started: false,
        });
        self.defer_refresh();
        self.suppress_click();
        self.request(Request::DragPrepare(serial), "clipboard_prepare_drag", args);
    }

    pub fn event_tx(&mut self, name: &str, payload: Value, tx: &mut Tx) -> bool {
        if name == "clipboard-navigation-key" {
            let key: Shortcut = parsed(payload);
            if self.visible && key.generation == self.navigation_generation {
                self.handle_shortcut(key, Some(tx), false);
            }
        } else if name == "clipboard-navigation-paused" {
            self.event(name, payload);
            tx.blur();
        } else if name == "native-drag" {
            self.native_drag_ready(payload);
            self.handoff_native_drag(tx);
        } else {
            return self.event(name, payload);
        }
        true
    }

    // The picker receives IPC for both windows. Only the window that started
    // this exact gesture can ask Rune to hand it off to the OS.
    fn handoff_native_drag(&mut self, tx: &mut Tx) -> bool {
        let Some(drag) = self
            .drag
            .as_mut()
            .filter(|d| d.source_window.as_deref() == tx.window_key())
        else {
            return false;
        };
        let Some(item) = drag.item.take() else {
            return false;
        };
        if tx
            .active_app_drag()
            .is_none_or(|current| current.id() != drag.gesture)
        {
            self.cancel_drag();
            return true;
        }
        // AppKit can still report a cached mouse-dragged event after release.
        #[cfg(target_os = "macos")]
        if self.host.native.borrow().is_some()
            && objc2_app_kit::NSEvent::pressedMouseButtons() & 1 == 0
        {
            tx.cancel_pointer();
            self.cancel_drag();
            return true;
        }
        tx.handoff_drag_out(item);
        true
    }

    fn cancel_drag(&mut self) {
        if let Some(drag) = self.drag.take() {
            self.suppress_click();
            if let Some(token) = drag.token {
                self.request(
                    Request::Ignore,
                    "clipboard_cancel_drag",
                    json!({ "token": token }),
                );
            }
        }
    }

    fn native_drag_ready(&mut self, payload: Value) {
        use base64::Engine as _;
        let Some(token) = payload["token"].as_str() else {
            return;
        };
        if !self.visible || self.drag.as_ref().and_then(|drag| drag.token.as_deref()) != Some(token)
        {
            self.request(
                Request::Ignore,
                "native_drag_completed",
                json!({"token": token, "dropped": false}),
            );
            return;
        }
        let mut item = rune::DragItem::new();
        for path in payload["files"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            item = item.file(path);
        }
        if let Some(text) = payload["text"].as_str() {
            item = item.text(text);
        }
        if let Some(html) = payload["html"].as_str() {
            item = item.data("text/html", html.as_bytes().to_vec());
        }
        if let Some(encoded) = payload["preview"].as_str()
            && let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(encoded)
        {
            item = item.image(rune::DragImage::png(bytes));
        }
        if item.is_empty() {
            self.request(
                Request::Ignore,
                "native_drag_completed",
                json!({"token": token, "dropped": false}),
            );
        } else if let Some(drag) = &mut self.drag {
            drag.item = Some(item);
        }
    }

    fn native_drag_finished(&mut self, outcome: rune::DragOutcome, tx: &Tx) {
        // Rune can deliver a stale end just before the next native start.
        if !self
            .drag
            .as_ref()
            .is_some_and(|drag| drag.started && drag.source_window.as_deref() == tx.window_key())
        {
            return;
        }
        if let Some(token) = self.drag.take().and_then(|drag| drag.token) {
            let dropped = matches!(
                outcome,
                rune::DragOutcome::Copied | rune::DragOutcome::Moved | rune::DragOutcome::Linked
            );
            self.request(
                Request::Ignore,
                "native_drag_completed",
                json!({"token": token, "dropped": dropped}),
            );
            self.suppress_click();
        }
    }

    fn drag_busy(&self) -> bool {
        self.drag.is_some()
    }

    fn suppress_click(&mut self) {
        self.suppress_click_until = Some(Instant::now() + Duration::from_millis(600));
    }

    fn click_suppressed(&self) -> bool {
        self.suppress_click_until
            .is_some_and(|until| Instant::now() < until)
    }

    pub(crate) fn reply_changed(&mut self, tag: String, result: Result<Value, String>) -> bool {
        let Some(request) = tag.parse().ok().and_then(|id| self.requests.get(&id)) else {
            return false;
        };
        let changed = match request {
            Request::Ignore => false,
            Request::Peers => self.menu.is_some(),
            Request::Application => result.as_ref().is_ok_and(|value| {
                value["id"].as_str() != self.target.as_ref().map(|app| app.id.as_str())
            }),
            Request::History(generation, _) | Request::Origins(generation) => {
                *generation == self.generation
            }
            _ => true,
        };
        self.reply(tag, result);
        self.visible && changed
    }

    pub fn reply(&mut self, tag: String, result: Result<Value, String>) {
        let Some(request) = tag.parse().ok().and_then(|key| self.requests.remove(&key)) else {
            return;
        };
        if !self.visible
            && !matches!(
                &request,
                Request::DragPrepare(_) | Request::Ignore | Request::MenuSync(_)
            )
        {
            return;
        }
        match request {
            Request::History(generation, cursor) if generation == self.generation => {
                match result.and_then(decode_reply) {
                    Ok(page) => self.history_loaded(page, cursor),
                    Err(error) => self.history_failed(error),
                }
            }
            Request::Application => {
                if let Ok(value) = result {
                    let target: Option<Application> = parsed(value);
                    if target.as_ref().map(|v| &v.id) != self.target.as_ref().map(|v| &v.id) {
                        self.layout.take();
                        self.target = target;
                        self.app_pins.clear();
                        self.app_pin_ids.clear();
                        self.menu_pin_ids.clear();
                        self.query_pins();
                        if let Some(id) = self.menu.as_ref().map(|menu| menu.id) {
                            self.query_menu_pins(id);
                        }
                        if self.filter == Filter::Collections {
                            self.collection_pins();
                        }
                    }
                }
            }
            Request::Pins(generation, app)
                if generation == self.generation
                    && self.target.as_ref().is_some_and(|v| v.id == app) =>
            {
                if let Ok(value) = result {
                    if self.interacting() && self.nearby.is_none() {
                        self.refresh_dirty = true;
                        return;
                    }
                    let anchor = (self.scroll >= 8.0)
                        .then(|| self.visible_anchor())
                        .flatten();
                    let old_first = self.rows().first().map(|item| item.id);
                    self.layout.take();
                    self.app_pins = parsed(value);
                    self.app_pin_ids = self.app_pins.iter().map(|item| item.id).collect();
                    if self.scroll < 8.0
                        && (self.selected.is_none() || self.selected == old_first)
                        && self.multi.is_empty()
                        && self.filter == Filter::All
                        && self.nearby.is_none()
                    {
                        self.selected = self.rows().first().map(|item| item.id);
                    }
                    self.restore_anchor(anchor);
                    self.reconcile_selection();
                    self.prefetch();
                }
            }
            Request::MenuPins(id, app)
                if self.menu.as_ref().is_some_and(|menu| menu.id == id)
                    && self.target.as_ref().is_some_and(|target| target.id == app) =>
            {
                if let Ok(value) = result {
                    self.menu_pin_ids = parsed::<Vec<Item>>(value)
                        .iter()
                        .map(|item| item.id)
                        .collect();
                }
            }
            Request::MenuSync(open) => {
                self.menu_host_pending = None;
                match result {
                    Ok(_) => {
                        self.menu_host_open = open;
                        self.sync_menu();
                    }
                    Err(error) => {
                        self.menu = None;
                        self.menu_action_wait = None;
                        self.menu_host_open = false;
                        self.error = error;
                    }
                }
            }
            Request::Settings => {
                if let Ok(value) = result {
                    self.settings(value);
                    if self.search.is_empty() {
                        self.keyboard_search = self.auto_search();
                        if self.keyboard_search {
                            self.queue_search_focus();
                        }
                    }
                }
            }
            Request::Labels(revision) if revision == self.labels_revision => {
                if let Ok(labels) = result.and_then(decode_reply) {
                    self.labels_loaded(labels);
                }
            }
            Request::Pinned => {
                if let Ok(value) = result {
                    self.pinned = value.as_bool().unwrap_or(false);
                }
            }
            Request::SetPinned(expected) => {
                if let Err(error) = result {
                    if self.pinned == expected {
                        self.pinned = !expected;
                    }
                    self.error = error;
                }
            }
            Request::Peers => {
                if let Ok(value) = result {
                    self.transfer_state(value);
                }
            }
            Request::Timeline(generation, mode, viewport) if generation == self.generation => {
                match result.and_then(decode_reply) {
                    Ok(page) => self.timeline_loaded(mode, page, viewport),
                    Err(error) => self.history_failed(error),
                }
            }
            Request::Origins(generation) if generation == self.generation => {
                if let Ok(value) = result {
                    self.origins = parsed::<Vec<(u64, u64)>>(value).into_iter().collect();
                }
            }
            Request::Row(id, revision, kind) => {
                if let Some(row) = self.row_assets.get_mut(&id)
                    && row.revision == revision
                {
                    if let Ok(value) = result {
                        match kind {
                            Kind::Html => {
                                row.html = value.as_str().map(str::to_owned);
                                if let Some(html) = row.html.clone() {
                                    self.render_row(id, revision, html);
                                }
                            }
                            Kind::Image => {
                                if let Some(queue) = &self.host.previews {
                                    if value.is_string() {
                                        queue(crate::Paint::Thumbnail(
                                            format!("thumb:{id}:{revision}"),
                                            value,
                                        ));
                                    }
                                } else {
                                    row.image = decode_image(&value);
                                }
                            }
                            Kind::Files => {
                                row.files = parsed(value);
                                row.file_error = false;
                            }
                            Kind::Text => {}
                        }
                    } else if kind == Kind::Files {
                        row.file_error = true;
                    }
                }
            }
            Request::Preview(serial, kind) => {
                if let Some(preview) = &mut self.preview
                    && preview.serial == serial
                {
                    preview.loading = false;
                    match result {
                        Ok(value) => match kind {
                            Kind::Text | Kind::Html => {
                                match decode_reply(value) {
                                    Ok(text) => {
                                        preview.text = Some(text);
                                    }
                                    Err(error) => preview.error = error,
                                }
                                self.render_preview();
                            }
                            Kind::Image => {
                                preview.image = decode_image(&value);
                                if preview.image.is_none() {
                                    preview.error = "Image preview unavailable".into();
                                }
                            }
                            Kind::Files => preview.files = parsed(value),
                        },
                        Err(error) => {
                            if kind == Kind::Image {
                                preview.image = self
                                    .row_assets
                                    .get(&preview.item.id)
                                    .and_then(|row| row.image.clone());
                            }
                            preview.error = error;
                            if kind.is_text() {
                                self.render_preview();
                            }
                        }
                    }
                }
            }
            Request::Ocr(serial) => {
                if let Some(preview) = &mut self.preview
                    && preview.serial == serial
                {
                    match result {
                        Ok(value) => preview.ocr = parsed::<Option<Ocr>>(value),
                        Err(_) => preview.ocr_error = true,
                    }
                }
            }
            Request::DragPrepare(serial) => {
                let current =
                    self.drag.as_ref().is_some_and(|drag| drag.serial == serial) && self.visible;
                match result {
                    Ok(value) => {
                        if let Some(token) = value["token"].as_str() {
                            if current {
                                if let Some(drag) = &mut self.drag {
                                    drag.token = Some(token.to_owned());
                                }
                                self.request(
                                    Request::DragStart(serial),
                                    "clipboard_start_drag",
                                    json!({"token": token}),
                                );
                            } else {
                                self.request(
                                    Request::Ignore,
                                    "clipboard_cancel_drag",
                                    json!({"token": token}),
                                );
                            }
                        } else if current {
                            self.drag = None;
                        }
                    }
                    Err(error) if current => {
                        self.drag = None;
                        self.drag_error = error;
                    }
                    Err(_) => {}
                }
            }
            Request::DragStart(serial) => {
                if self.drag.as_ref().is_some_and(|drag| drag.serial == serial)
                    && let Err(error) = result
                {
                    self.cancel_drag();
                    self.drag_error = error;
                }
            }
            Request::SearchFocus(serial) if serial == self.focus_request => match result {
                Ok(_) => {
                    self.keyboard_search = true;
                    self.queue_search_focus();
                }
                Err(error) => {
                    self.keyboard_search = false;
                    self.error = error;
                }
            },
            Request::NavigationRelease(serial)
                if serial == self.focus_request && !self.keyboard_search =>
            {
                match result {
                    Ok(value) => {
                        self.navigation_generation = value.as_u64().unwrap_or_default();
                        self.request(
                            Request::Navigation,
                            "activate_clipboard_navigation",
                            json!({}),
                        );
                    }
                    Err(error) => self.error = error,
                }
            }
            Request::Navigation | Request::OtherEditing => match result {
                Ok(value) => self.navigation_generation = value.as_u64().unwrap_or_default(),
                Err(error) => self.error = error,
            },
            Request::Collection(reply) => self.collection_reply(reply, result),
            Request::Action(completion) => self.complete(completion, result),
            _ => {}
        }
    }

    fn complete(&mut self, completion: Completion, result: Result<Value, String>) {
        match completion {
            Completion::Paste { .. } | Completion::Continuous | Completion::DeleteSelected => {
                self.pasting = false;
                self.ocr_pasting = false;
            }
            _ => {}
        }
        let value = match result {
            Ok(value) => value,
            Err(error) => {
                if matches!(
                    completion,
                    Completion::Paste { .. } | Completion::Continuous
                ) {
                    self.paste_error = error.clone();
                } else if self.labeling.is_none() {
                    self.error = error.clone();
                }
                if let Some(preview) = &mut self.preview {
                    preview.error = error.clone();
                }
                if self.labeling.is_some() {
                    self.paste_error = error;
                }
                return;
            }
        };
        match completion {
            Completion::Reload => self.load(false, true),
            Completion::CopyAndHide => self.host.hide(),
            Completion::ClosePreview => self.close_preview(),
            Completion::Editor => {
                self.editing_html = None;
                self.close_preview();
            }
            Completion::LabelsSaved => {
                self.labeling = None;
                self.load(false, true);
            }
            Completion::LabelCreated => {
                let label: Label = parsed(value);
                if !label.id.is_empty() {
                    if let Some(dialog) = &mut self.labeling {
                        if dialog.item.is_some() && !dialog.selected.contains(&label.id) {
                            dialog.selected.push(label.id.clone());
                        }
                        dialog.name.clear();
                        self.inputs.remove("clipboard-new-label");
                    }
                    self.labels.retain(|existing| existing.id != label.id);
                    self.labels.push(label);
                    self.query_labels();
                }
            }
            Completion::LabelDeleted(id) => {
                self.labels.retain(|label| label.id != id);
                if let Some(dialog) = &mut self.labeling {
                    dialog.selected.retain(|label| *label != id);
                }
                if self.label.as_ref() == Some(&id) {
                    self.filter_label(None);
                } else {
                    self.load(false, true);
                }
                self.query_labels();
            }
            Completion::Paste {
                clear_selection,
                close_preview,
            } => {
                if clear_selection {
                    self.clear_selection();
                }
                if close_preview {
                    self.close_preview();
                }
            }
            Completion::Continuous => self.clear_selection(),
            Completion::DeleteSelected => {
                self.clear_selection();
                self.load(false, true);
            }
            Completion::ErrorOnly => {}
        }
    }

    pub fn key(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
        let key = match &ev.key {
            Key::Escape => "Escape".into(),
            Key::Enter => "Enter".into(),
            Key::Tab => "Tab".into(),
            Key::Up => "ArrowUp".into(),
            Key::Down => "ArrowDown".into(),
            Key::Left => "ArrowLeft".into(),
            Key::Right => "ArrowRight".into(),
            Key::PageUp => "PageUp".into(),
            Key::PageDown => "PageDown".into(),
            Key::Home => "Home".into(),
            Key::End => "End".into(),
            Key::ContextMenu => "ContextMenu".into(),
            Key::Text(text) => text.clone(),
            Key::Command(key) => key.to_string(),
            _ => return false,
        };
        let code = match tx.physical_key() {
            Some(key) => format!("{key:?}"),
            None => String::new(),
        };
        let other_text = tx.text_focused() && tx.focused() != Some(SEARCH_KEY);
        let shortcut = Shortcut {
            key,
            code,
            ctrl_key: ev.mods.ctrl,
            meta_key: ev.mods.cmd,
            alt_key: ev.mods.alt,
            shift_key: ev.mods.shift,
            repeat: tx.key_repeat(),
            generation: 0,
        };
        self.handle_shortcut(shortcut, Some(tx), other_text)
    }

    fn handle_shortcut(&mut self, ev: Shortcut, mut tx: Option<&mut Tx>, other_text: bool) -> bool {
        let key = ev.key.as_str();
        let primary = ev.ctrl_key || ev.meta_key;
        let plain = !primary && !ev.alt_key && !ev.shift_key;
        let base = if let Some(letter) = ev.code.strip_prefix("Key") {
            letter.to_ascii_lowercase()
        } else {
            key.to_ascii_lowercase()
        };
        if self.menu.is_some() {
            return self.menu_key(key);
        }
        if self.preview_menu_key(key, ev.repeat) {
            return true;
        }
        if key == "Escape" {
            if let Some(preview) = &mut self.preview
                && preview.item.kind == Kind::Image
                && !preview.selection.is_empty()
            {
                preview.selection.clear();
                preview.ocr_range = None;
                return true;
            }
            if self.drag_busy() {
                self.cancel_drag();
            } else if (self.filter == Filter::Collections || self.collection.capture.is_some())
                && self.collection_close_page()
            {
                return true;
            } else if !self.multi.is_empty() {
                self.clear_selection();
            } else if self.editing_html.is_some() {
                self.editing_html = None;
            } else if self.pending_delete {
                self.pending_delete = false;
            } else if self.preview.is_some() {
                self.close_preview();
            } else if let Some(dialog) = &mut self.labeling {
                if dialog.color_picker {
                    dialog.color_picker = false;
                    self.inputs.remove("clipboard-label-color");
                } else {
                    self.labeling = None;
                }
            } else if self.label_menu {
                self.label_menu = false;
                self.label_menu_pinned = false;
            } else if self.nearby.is_some() {
                self.return_to_search();
            } else {
                self.host.hide();
            }
            return true;
        }
        if self.preview.is_some() {
            if plain && matches!(key, "ArrowUp" | "ArrowDown") {
                self.move_selection(if key == "ArrowDown" { 1 } else { -1 });
                return true;
            }
            if primary && !ev.shift_key && !ev.alt_key && !other_text {
                if base == "a"
                    && let Some((width, height)) = self
                        .preview_pixels
                        .as_ref()
                        .map(|frame| (frame.width, frame.height))
                    && let Some(preview) = &mut self.preview
                    && !preview.source_mode
                    && preview.item.kind.is_text()
                {
                    let serial = preview.serial;
                    preview.selection_region = Some([0.0, 0.0, width, height]);
                    self.host.select_html_all(self.html_preview_tag(serial));
                    return true;
                }
                if base == "a"
                    && let Some(preview) = &mut self.preview
                    && let Some(text) = &preview.text
                    && !preview.loading
                    && (preview.showing_source() || text.safe_html.is_none())
                {
                    let mut edit = rune::TextEdit::new(&text.source);
                    edit.set_selection(0, text.source.len());
                    preview.selection.clone_from(&text.source);
                    self.inputs.insert("clipboard-preview-source".into(), edit);
                    return true;
                }
                if base == "c"
                    && let Some(content) = self
                        .preview
                        .as_ref()
                        .filter(|preview| {
                            preview.item.kind.is_text() && !preview.selection.is_empty()
                        })
                        .map(|preview| preview.selection.clone())
                {
                    self.action(
                        "clipboard_copy_text",
                        json!({"content": content}),
                        Completion::ErrorOnly,
                    );
                    return true;
                }
            }
            if let Some(preview) = &mut self.preview
                && preview.item.kind == Kind::Image
            {
                if primary
                    && !ev.alt_key
                    && base == "a"
                    && let Some(ocr) = &preview.ocr
                {
                    preview.selection = ocr.text.clone();
                    preview.ocr_range = Some((0, ocr.characters().len()));
                    return true;
                }
                if primary && !ev.alt_key && base == "c" && !preview.selection.is_empty() {
                    let text = preview.selection.clone();
                    self.copy_text(text);
                    return true;
                }
            }
            if plain && key == "Enter" {
                if !ev.repeat
                    && let Some(preview) = &self.preview
                {
                    view::preview_action(self, preview.item.id, true);
                }
                return true;
            }
            if plain && (key == " " || ev.code == "Space") {
                if !ev.repeat {
                    self.close_preview();
                }
                return true;
            }
            return false;
        }
        if self.label_menu && matches!(key, "ArrowUp" | "ArrowDown" | "Enter") {
            let all = self.label_search.trim().is_empty();
            let count = self.matching_labels().len() + usize::from(all);
            if key == "ArrowDown" {
                self.active_label = (self.active_label + 1).min(count.saturating_sub(1));
            } else if key == "ArrowUp" {
                self.active_label = self.active_label.saturating_sub(1);
            } else if all && self.active_label == 0 {
                self.filter_label(None);
            } else if let Some(label) = self
                .matching_labels()
                .get(self.active_label.saturating_sub(usize::from(all)))
            {
                self.filter_label(Some(label.id.clone()));
            }
            if self.label_menu
                && let Some(tx) = tx.as_deref_mut()
            {
                tx.scroll_into_view(format!("clipboard-label-option-{}", self.active_label));
            }
            return true;
        }
        if self.labeling.is_some()
            || self.editing_html.is_some()
            || self.pending_delete
            || self.drag_busy()
        {
            return false;
        }
        if self.filter == Filter::Collections || self.collection.capture.is_some() {
            return if other_text {
                false
            } else {
                self.collection_key(&ev)
            };
        }
        if other_text {
            return false;
        }
        if primary && !ev.alt_key && !ev.shift_key && base == "f" {
            if self.keyboard_search {
                self.search_focus(false);
                if let Some(id) = self.selected
                    && let Some(tx) = tx.as_deref_mut()
                {
                    tx.focus(format!("clipboard-row-{id}"), false);
                }
            } else {
                self.focus_search(tx, true);
            }
            return true;
        }
        if primary && !ev.alt_key && !ev.shift_key && base == "k" {
            self.open_keyboard_menu();
            return true;
        }
        if key == "#" && !self.keyboard_search && !primary && !ev.alt_key {
            self.open_label_menu(true);
            if let Some(tx) = tx {
                tx.focus_when_shown("clipboard-label-search", true);
            }
            return true;
        }
        if key == "Tab" && !primary && !ev.alt_key {
            if self.keyboard_search && !ev.shift_key {
                self.search_focus(false);
                if let Some(id) = self.selected
                    && let Some(tx) = tx
                {
                    tx.focus(format!("clipboard-row-{id}"), false);
                }
            } else if !self.keyboard_search {
                self.move_selection(if ev.shift_key { -1 } else { 1 });
            } else {
                return false;
            }
            return true;
        }
        if plain
            && matches!(
                key,
                "ArrowDown" | "ArrowUp" | "PageUp" | "PageDown" | "Home" | "End"
            )
        {
            match key {
                "ArrowDown" => self.move_selection(1),
                "ArrowUp" => self.move_selection(-1),
                "PageDown" => self.queue_scroll(ScrollRequest::Page(1)),
                "PageUp" => self.queue_scroll(ScrollRequest::Page(-1)),
                "Home" if !self.keyboard_search => self.queue_scroll(ScrollRequest::Offset(0.0)),
                "End" if !self.keyboard_search => {
                    let bottom = self
                        .rows()
                        .iter()
                        .map(|item| self.row_height(item))
                        .sum::<f32>();
                    self.queue_scroll(ScrollRequest::Offset(bottom));
                }
                _ => return false,
            }
            return true;
        }
        if key == "Enter" && !ev.alt_key && (!primary || !self.multi.is_empty()) {
            if !ev.repeat {
                self.paste_selected(ev.shift_key);
            }
            return true;
        }
        if primary && !ev.alt_key && !ev.shift_key {
            if let Some(key) = ev
                .code
                .strip_prefix("Digit")
                .or_else(|| ev.code.strip_prefix("Numpad"))
                .unwrap_or(key)
                .parse::<usize>()
                .ok()
                .filter(|rank| (1..=9).contains(rank))
            {
                if !ev.repeat
                    && self.multi.is_empty()
                    && let Some(id) = self.quick_ids().get(key - 1).copied()
                {
                    self.paste_item(id, "source");
                }
                return true;
            }
            if base == "a" && !self.keyboard_search {
                self.select_all();
                return true;
            }
        }
        if plain
            && (key == " " || ev.code == "Space")
            && (!self.keyboard_search || self.search.is_empty())
            && self.multi.is_empty()
            && let Some(id) = self.selected
        {
            if !ev.repeat {
                self.open_preview(id);
            }
            return true;
        }
        if self.keyboard_search || !plain {
            return false;
        }
        if base == "/" || ev.code == "Slash" {
            self.focus_search(tx, false);
            return true;
        }
        if matches!(base.as_str(), "j" | "k") {
            self.move_selection(if base == "j" { 1 } else { -1 });
            return true;
        }
        let Some(id) = self.selected else {
            return false;
        };
        match base.as_str() {
            "c" => self.action(
                "clipboard_copy_record",
                json!({ "id": id }),
                Completion::CopyAndHide,
            ),
            "f" => self.favorite(id),
            "e" => self.edit(id, false),
            "l" => self.open_labels(Some(id)),
            "arrowright" | "contextmenu" => self.open_keyboard_menu(),
            _ => return false,
        }
        true
    }

    fn open_keyboard_menu(&mut self) {
        if let Some(id) = self.selected {
            let y = self
                .row_start(id)
                .map_or(180.0, |top| (top - self.scroll).max(0.0) + 150.0);
            self.open_menu(id, (self.list_width() - 34.0).max(150.0), y);
        }
    }

    fn menu_key(&mut self, key: &str) -> bool {
        let Some(menu) = &self.menu else {
            return false;
        };
        let Some(item) = self.record(menu.id) else {
            self.close_menu();
            return true;
        };
        let entries = self.menu_entries(menu.page, item);
        let active = menu.active;
        let action = entries.get(active).and_then(|entry| entry.action.clone());
        match key {
            "Escape" => self.close_menu(),
            "ArrowLeft" if menu.page != MenuPage::Root => self.menu_back(),
            "ArrowDown" | "ArrowUp" | "Home" | "End" => {
                let options: Vec<_> = entries
                    .iter()
                    .enumerate()
                    .filter(|(_, value)| value.action.is_some())
                    .map(|(index, _)| index)
                    .collect();
                if !options.is_empty() {
                    let position = options.iter().position(|index| *index == active);
                    let count = options.len();
                    let next = match key {
                        "Home" => 0,
                        "End" => count - 1,
                        "ArrowDown" => position.map_or(0, |index| (index + 1) % count),
                        _ => position.map_or(count - 1, |index| (index + count - 1) % count),
                    };
                    if let Some(menu) = &mut self.menu {
                        menu.active = options[next];
                    }
                }
            }
            "Enter" | " " => {
                if let Some(action) = action {
                    self.menu_action(action);
                }
            }
            "ArrowRight" => {
                if let Some(action @ Action::Submenu(_)) = action {
                    self.menu_action(action);
                }
            }
            _ => {}
        }
        true
    }
}

fn translations() -> &'static HashMap<&'static str, HashMap<String, String>> {
    static CATALOGS: std::sync::OnceLock<HashMap<&str, HashMap<String, String>>> =
        std::sync::OnceLock::new();
    CATALOGS.get_or_init(|| {
        [
            ("en", include_str!("../../../frontend/src/locales/en.json")),
            ("de", include_str!("../../../frontend/src/locales/de.json")),
            ("es", include_str!("../../../frontend/src/locales/es.json")),
            ("fr", include_str!("../../../frontend/src/locales/fr.json")),
            ("ja", include_str!("../../../frontend/src/locales/ja.json")),
            ("ko", include_str!("../../../frontend/src/locales/ko.json")),
            ("pt", include_str!("../../../frontend/src/locales/pt.json")),
        ]
        .into_iter()
        .map(|(code, source)| (code, serde_json::from_str(source).unwrap_or_default()))
        .collect()
    })
}

fn parsed<T: DeserializeOwned + Default>(value: Value) -> T {
    serde_json::from_value(value).unwrap_or_default()
}

fn decode_reply<T: DeserializeOwned>(value: Value) -> Result<T, String> {
    serde_json::from_value(value).map_err(|error| error.to_string())
}

fn toggle<T: PartialEq>(items: &mut Vec<T>, value: T) {
    if let Some(index) = items.iter().position(|item| *item == value) {
        items.remove(index);
    } else {
        items.push(value);
    }
}

fn code_like(value: &str) -> bool {
    value.contains('\n')
        || ["git ", "npm ", "pnpm ", "yarn ", "cargo ", "cd "]
            .iter()
            .any(|prefix| value.trim_start().starts_with(prefix))
}

pub(super) fn decode_image(value: &Value) -> Option<Rendered> {
    use base64::Engine as _;
    let value = value.as_str()?;
    let bytes = if let Some((_, data)) = value
        .strip_prefix("data:")
        .and_then(|data| data.split_once(','))
    {
        base64::engine::general_purpose::STANDARD
            .decode(data)
            .ok()?
    } else {
        std::fs::read(value).ok()?
    };
    let image = image::load_from_memory(&bytes).ok()?.into_rgba8();
    let (width, height) = image.dimensions();
    Some(Rendered {
        pixels: rune::Pixels::from_rgba(width, height, image.into_raw()),
        width: width as f32,
        height: height as f32,
        selection: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_ticks_and_unchanged_target_preserve_the_view() {
        let mut s = State::default();
        s.shown(Value::Null);
        let target = |s: &State| {
            s.requests
                .iter()
                .find_map(|(id, r)| matches!(r, Request::Application).then(|| id.to_string()))
                .unwrap()
        };
        assert!(!s.event("tick", Value::Null));
        assert!(!s.reply_changed(target(&s), Ok(Value::Null)));
        s.query_target();
        assert!(s.reply_changed(target(&s), Ok(json!({"id":"app","name":"App"}))));
        s.query_target();
        assert!(!s.reply_changed(target(&s), Ok(json!({"id":"app","name":"App"}))));
        assert!(!s.event("tick", Value::Null));
        s.notice = "test".into();
        s.notice_until = Some(Instant::now());
        assert!(s.event("tick", Value::Null));
        assert!(s.notice.is_empty());
        assert!(!s.event("tick", Value::Null));
        s.items.push(Item::default());
        s.last_time_refresh = Some(Instant::now() - Duration::from_secs(61));
        assert!(s.event("tick", Value::Null));
        assert!(!s.event("tick", Value::Null));
    }

    #[test]
    fn retired_panel_replies_cannot_consume_new_requests() {
        let mut old = State::default();
        old.request(Request::Ignore, "clipboard_labels", Value::Null);
        let old_tag = old.requests.keys().next().unwrap().to_string();
        let mut new = State::default();
        new.request(Request::Ignore, "clipboard_labels", Value::Null);
        new.reply(old_tag, Ok(Value::Null));
        assert_eq!(new.requests.len(), 1);
    }

    #[test]
    fn quick_paste_targets_only_rows_visible_in_scrollport() {
        let mut state = State {
            viewport_height: 340.0,
            viewport_width: 540.0,
            scroll: 256.0,
            ..State::default()
        };
        state.items = (1..=12)
            .map(|id| Item {
                id,
                preview: "Short text".into(),
                ..Item::default()
            })
            .collect();
        assert_eq!(state.quick_ids().first(), Some(&4));
        assert!(!state.quick_ids().contains(&1));
    }

    #[test]
    fn indexed_shortcuts_follow_pinned_rows_and_width_changes() {
        let mut state = State {
            items: (1..=500)
                .map(|id| Item {
                    id,
                    kind: if id % 3 == 0 { Kind::Image } else { Kind::Text },
                    preview: "文".repeat(30),
                    ..Item::default()
                })
                .collect(),
            ..State::default()
        };
        state.app_pins.push(state.items[6].clone());
        assert_eq!(state.layout().len(), 500);
        assert_eq!(state.row_start(7), Some(8.));
        let wide = state.row_start(1).unwrap();
        assert!(state.viewport_changed(360., 550., 1., false));
        assert!(state.row_start(1).unwrap() > wide);
        assert!(!state.viewport_changed(360., 550., 1., false));
        for scroll in [0., 8., 67., 111., 301., 19500., 45123.] {
            state.scroll = scroll;
            let mut expected = vec![];
            let mut top = 8.;
            for item in state.rows() {
                let height = state.row_height(item) - 8.;
                let visible = (top + height).min(scroll + 550.) - top.max(scroll);
                if visible >= height / 2. {
                    expected.push(item.id);
                }
                top += height + 8.;
            }
            assert_eq!(state.quick_ids(), expected);
            let (id, offset) = state.visible_anchor().unwrap();
            assert_eq!(state.row_start(id), Some(scroll + offset));
        }
    }

    #[test]
    fn small_scroll_reuses_cards_and_late_thumbnails_do_not_repopulate_cache() {
        let mut state = State {
            visible: true,
            items: (1..=500)
                .map(|id| Item {
                    id,
                    kind: Kind::Image,
                    updated_at_ms: 7,
                    ..Item::default()
                })
                .collect(),
            ..State::default()
        };
        let image = || {
            Ok(Rendered {
                pixels: rune::Pixels::from_rgba(1, 1, vec![0; 4]),
                width: 1.,
                height: 1.,
                selection: None,
            })
        };
        state.prefetch();
        assert!(!state.scrolled(1.));
        assert!(state.row_assets.contains_key(&1));
        assert!(state.scrolled(30000.));
        state.rendered("thumb:1:7".into(), image());
        assert!(!state.row_assets.contains_key(&1));
        let id = state.quick_ids()[0];
        state.rendered(format!("thumb:{id}:6"), image());
        assert!(state.row_assets[&id].image.is_none());
        state.rendered(format!("thumb:{id}:7"), image());
        assert!(state.row_assets[&id].image.is_some());
    }

    #[test]
    fn multi_selection_preserves_order_when_toggled() {
        let mut ids = vec![3, 1, 2];
        toggle(&mut ids, 1);
        toggle(&mut ids, 4);
        assert_eq!(ids, vec![3, 2, 4]);
    }
}

#[cfg(all(test, feature = "headless"))]
mod native_tests {
    use super::*;
    use crate::protocol::Request as HostRequest;
    use rune::{Env, Mods, Runtime};
    use std::sync::mpsc;

    fn runtime() -> (Runtime<State>, mpsc::Receiver<HostRequest>) {
        let (tx, rx) = mpsc::channel();
        let mut state = State {
            host: Host {
                label: "clipboard".into(),
                requests: Some(tx),
                ..Host::default()
            },
            visible: true,
            language: "enUs".into(),
            ..State::default()
        };
        state.items = (1..=65)
            .map(|id| Item {
                id,
                available: true,
                preview: format!("Clipboard record {id}"),
                ..Item::default()
            })
            .collect();
        state.selected = Some(1);
        let mut runtime = Runtime::new(state, view, (540.0, 820.0), Env::new(false, 1.0));
        runtime.frame(0.0);
        (runtime, rx)
    }

    #[test]
    fn long_previews_wrap_inside_the_card_even_in_multi_selection() {
        let mut state = State {
            visible: true,
            ..State::default()
        };
        let cases = [
            (Kind::Text, "/Documents/", 180, 2),
            (Kind::Text, "https://example.org/", 180, 2),
            (Kind::Text, "git switch ", 180, 3),
            (Kind::Html, "HTML ", 180, 3),
            // Estimated as a single line, but too wide to fit without truncation.
            (Kind::Text, "", 44, 1),
        ];
        for (kind, prefix, length, _) in cases {
            state.items.push(Item {
                id: state.items.len() as u64 + 1,
                kind,
                preview: format!("{prefix}{}", "W".repeat(length)),
                available: true,
                ..Item::default()
            });
        }
        let mut rt = Runtime::new(state, view, (420., 794.), Env::new(false, 2.));
        for multi in [false, true] {
            if multi {
                rt.update(|s, _| s.capture_multi_selection());
            }
            rt.frame(0.);
            let elements = rt.elements();
            for (item, (_, _, _, lines)) in rt.state.items.iter().zip(cases) {
                let key = format!("clipboard-row-{}", item.id);
                let card = elements
                    .iter()
                    .find(|e| e.key.as_ref() == Some(&key))
                    .unwrap();
                let text = elements
                    .iter()
                    .find(|e| e.text.as_ref() == Some(&item.preview))
                    .unwrap();
                let [width, height] = text.text_size.unwrap();
                assert!(text.text_cut, "{key}");
                let line_height = text.text_style.as_ref().unwrap().line_height;
                assert_eq!((height / line_height).round() as usize, lines, "{key}");
                assert!(text.rect[0] + width <= card.rect[0] + card.rect[2] - 14.);
                assert!(text.rect[1] + height <= card.rect[1] + card.rect[3] - layout::META_HEIGHT);
            }
        }
    }

    #[test]
    fn filter_indicator_follows_the_last_click_without_moving_hit_targets() {
        for reduced in [false, true] {
            let (mut runtime, _commands) = runtime();
            runtime.set_system_reduced_motion(reduced);
            runtime.frame(0.);
            let text = runtime.find("clipboard-filter-text").unwrap();
            let favorites = runtime.find("clipboard-filter-favorite").unwrap();
            for (target, expected) in [(favorites, Filter::Favorites), (text, Filter::Text)] {
                runtime.pointer_down(target.0, target.1);
                runtime.pointer_up(target.0, target.1);
                runtime.frame(1. / 60.);
                assert_eq!(runtime.state.filter, expected);
                if reduced {
                    assert_eq!(runtime.find("clipboard-filter-highlight"), Some(target));
                }
            }
            for _ in 0..40 {
                runtime.frame(1. / 60.);
            }
            assert_eq!(runtime.find("clipboard-filter-highlight"), Some(text));
            assert_eq!(runtime.find("clipboard-filter-favorite"), Some(favorites));
        }
    }

    #[test]
    fn switching_to_collections_unmounts_history_on_the_first_frame() {
        let (mut rt, _commands) = runtime();
        assert!(rt.find(LIST_KEY).is_some());
        let (x, y) = rt.find("clipboard-filter-collection").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1. / 60.);
        assert_eq!(rt.state.filter, Filter::Collections);
        assert!(!rt.elements().iter().any(|e| {
            e.key.as_deref() == Some(LIST_KEY)
                || e.key
                    .as_deref()
                    .is_some_and(|k| k.starts_with("clipboard-row-"))
        }));
    }

    #[test]
    fn wheel_updates_shortcuts_without_moving_the_keyboard_selection() {
        let (mut runtime, _commands) = runtime();
        runtime.wheel(250., 350., -2000.);
        for step in 1..=30 {
            runtime.frame(f64::from(step) / 60.);
        }
        assert!(runtime.state.scroll > 0.);
        assert!(runtime.state.quick_ids()[0] > 1);
        assert_eq!(runtime.state.selected, Some(1));
    }

    #[test]
    fn sort_changes_refresh_the_visible_history_once() {
        let (mut runtime, commands) = runtime();
        let queries = || {
            commands.try_iter().filter(|request| {
            matches!(request, HostRequest::Call { command, .. } if command == "clipboard_history")
        }).count()
        };
        runtime
            .state
            .settings(json!({"clipboardSortBy":"createdAt"}));
        assert_eq!(queries(), 0);
        runtime
            .state
            .settings(json!({"clipboardSortBy":"updatedAt"}));
        assert_eq!(queries(), 1);
        runtime
            .state
            .settings(json!({"clipboardSortBy":"updatedAt"}));
        assert_eq!(queries(), 0);
        runtime.state.hidden();
        runtime
            .state
            .settings(json!({"clipboardSortBy":"createdAt"}));
        assert_eq!(queries(), 0);
    }

    #[test]
    fn native_results_select_order_and_dispatch_paste() {
        let (mut runtime, commands) = runtime();
        let select_all = KeyEvent {
            key: Key::Command('a'),
            mods: Mods {
                cmd: true,
                ..Mods::default()
            },
        };
        runtime.update(|state, tx| assert!(state.key(&select_all, tx)));
        assert_eq!(runtime.state.multi, (1..=65).collect::<Vec<_>>());
        runtime.update(|state, tx| {
            assert!(state.key(
                &KeyEvent {
                    key: Key::Enter,
                    mods: Mods::default()
                },
                tx
            ));
        });
        let paste = commands.try_iter().find(|request| {
            matches!(request,
            HostRequest::Call { command, .. } if command == "clipboard_paste_records")
        });
        let Some(HostRequest::Call { args, .. }) = paste else {
            panic!("ordered paste was not dispatched");
        };
        assert_eq!(args["ids"], json!((1..=65).collect::<Vec<_>>()));
        assert_eq!(args["sequential"], false);
    }

    #[test]
    fn native_search_field_preserves_text_and_queries_latest_input() {
        let (mut runtime, commands) = runtime();
        let (x, y) = runtime.find(SEARCH_KEY).expect("search built");
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.01);
        let search = runtime
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some(SEARCH_KEY))
            .unwrap();
        assert!(
            search.focused,
            "search field did not take focus: {search:?}"
        );
        for input in ["设", "备", "同", "步"] {
            runtime.key(KeyEvent {
                key: Key::Text(input.into()),
                mods: Mods::default(),
            });
            runtime.frame(0.02);
        }
        assert_eq!(runtime.state.search, "设备同步");
        runtime.update(|state, _| {
            state.search_due = Some(Instant::now());
            state.tick();
        });
        let history = commands.try_iter().find(|request| {
            matches!(request,
            HostRequest::Call { command, .. } if command == "clipboard_history")
        });
        let Some(HostRequest::Call { args, .. }) = history else {
            panic!("search was not dispatched");
        };
        assert_eq!(args["search"], "设备同步");
    }

    #[test]
    fn native_drag_releases_without_starting_a_late_prepare() {
        let (mut runtime, commands) = runtime();
        let (x, y) = runtime
            .find("clipboard-row-1")
            .expect("first history card built");
        runtime.pointer_down(x, y);
        runtime.pointer_move(x + 18.0, y);
        runtime.frame(0.03);
        let prepare = commands.try_iter().find(|request| {
            matches!(request,
            HostRequest::Call { command, .. } if command == "clipboard_prepare_drag")
        });
        let Some(HostRequest::Call { tag, args, .. }) = prepare else {
            panic!("native drag preparation was not dispatched");
        };
        assert_eq!(args, json!({"ids": [1], "mode": "auto", "selection": null}));
        runtime.pointer_up(x + 18.0, y);
        runtime.frame(0.05);
        assert!(!runtime.state.drag_busy());
        runtime.update(|state, _| {
            state.reply(tag, Ok(json!({"token":"late","kind":"text","count":1})))
        });
        let issued: Vec<_> = commands
            .try_iter()
            .filter_map(|request| {
                let HostRequest::Call { command, .. } = request else {
                    return None;
                };
                Some(command)
            })
            .collect();
        assert!(
            issued
                .iter()
                .any(|command| command == "clipboard_cancel_drag")
        );
        assert!(
            !issued
                .iter()
                .any(|command| command == "clipboard_start_drag")
        );
    }

    fn prepared_drag() -> (Runtime<State>, mpsc::Receiver<HostRequest>, f32, f32) {
        let (mut runtime, commands) = runtime();
        let (x, y) = runtime
            .find("clipboard-row-1")
            .expect("first history card built");
        runtime.pointer_down(x, y);
        runtime.pointer_move(x + 18.0, y);
        runtime.frame(0.03);
        let prepare = commands
            .try_iter()
            .find_map(|request| match request {
                HostRequest::Call { command, tag, .. } if command == "clipboard_prepare_drag" => {
                    Some(tag)
                }
                _ => None,
            })
            .expect("prepare");
        runtime.update(|state, _| {
            state.reply(
                prepare,
                Ok(json!({"token": "prepared", "kind": "text", "count": 1})),
            )
        });
        assert!(commands.try_iter().any(|request| matches!(request,
            HostRequest::Call { command, args, .. } if command == "clipboard_start_drag" && args["token"] == "prepared")));
        (runtime, commands, x + 18., y)
    }

    #[test]
    fn released_drag_cancels_when_native_data_arrives_before_the_next_frame() {
        let (mut runtime, commands, x, y) = prepared_drag();
        runtime.pointer_up(x, y);
        // The host can deliver the item before Rune dispatches the queued release.
        runtime.update(|state, tx| {
            state.event_tx(
                "native-drag",
                json!({"token": "prepared", "text": "Example"}),
                tx,
            );
        });
        runtime.frame(0.06);
        assert!(runtime.take_drag_out().is_none());
        assert!(!runtime.state.drag_busy());
        assert!(commands.try_iter().any(|request| matches!(request,
            HostRequest::Call { command, args, .. } if command == "clipboard_cancel_drag" && args["token"] == "prepared")));
    }

    #[test]
    fn stale_drag_end_does_not_clear_a_new_gesture_and_host_recovery_unlocks_it() {
        let (mut runtime, commands, _, _) = prepared_drag();
        runtime.update(|state, tx| {
            state.event_tx("clipboard-drag-ended", json!({"token": "old"}), tx);
            state.event_tx(
                "native-drag",
                json!({"token": "prepared", "text": "Example"}),
                tx,
            );
            state.native_drag_finished(rune::DragOutcome::Cancelled, tx);
        });
        assert!(runtime.take_drag_out().is_some());
        runtime.frame(0.06);
        assert!(runtime.state.drag_busy());
        assert!(!commands.try_iter().any(|request| matches!(request,
            HostRequest::Call { command, .. } if command == "native_drag_completed")));
        runtime.update(|state, tx| {
            state.event_tx(
                "clipboard-drag-ended",
                json!({"token": "prepared", "outcome": "cancelled"}),
                tx,
            );
        });
        assert!(!runtime.state.drag_busy());
    }

    #[test]
    fn prepared_drag_hands_plain_and_rich_formats_to_rune_once() {
        let (mut runtime, commands, _, _) = prepared_drag();
        runtime.update(|state, tx| {
            state.event_tx("native-drag", json!({
            "token": "prepared", "text": "Example", "html": "<strong>Example</strong>", "files": []
        }), tx);
        });
        let native = runtime.take_drag_out().expect("Rune system drag");
        assert_eq!(native.item.plain_text(), Some("Example"));
        assert_eq!(
            native.item.data_for("text/html"),
            Some(b"<strong>Example</strong>".as_slice())
        );
        runtime
            .drag_end_sink()
            .borrow_mut()
            .push((native.path, rune::DragOutcome::Copied));
        runtime.frame(0.08);
        assert!(commands.try_iter().any(|request| matches!(request,
            HostRequest::Call { command, args, .. } if command == "native_drag_completed" && args["dropped"] == true)));
    }

    #[test]
    fn paste_waits_for_the_native_context_menu_flag_to_close() {
        let (mut runtime, commands) = runtime();
        runtime.update(|state, _| state.open_menu(1, 40.0, 145.0));
        let open = commands
            .try_iter()
            .find_map(|request| match request {
                HostRequest::Call {
                    tag, command, args, ..
                } if command == "set_clipboard_context_menu_open" && args["open"] == true => {
                    Some(tag)
                }
                _ => None,
            })
            .unwrap();
        runtime.update(|state, _| state.menu_action(Action::Paste("source")));
        assert!(!commands.try_iter().any(|request| matches!(request,
            HostRequest::Call { command, .. } if command == "clipboard_paste_record_as")));
        runtime.update(|state, _| state.reply(open, Ok(Value::Null)));
        let close = commands
            .try_iter()
            .find_map(|request| match request {
                HostRequest::Call {
                    tag, command, args, ..
                } if command == "set_clipboard_context_menu_open" && args["open"] == false => {
                    Some(tag)
                }
                _ => None,
            })
            .unwrap();
        runtime.update(|state, _| state.reply(close, Ok(Value::Null)));
        assert!(commands.try_iter().any(|request| matches!(request,
            HostRequest::Call { command, args, .. }
                if command == "clipboard_paste_record_as" && args == json!({"id": 1, "mode": "source"}))));
    }

    #[test]
    fn native_content_menu_stays_inside_narrow_window() {
        let (mut runtime, _) = runtime();
        runtime.update(|state, _| {
            state.viewport_width = 418.0;
            state.viewport_height = 410.0;
            state.open_menu(1, 415.0, 570.0);
        });
        runtime.frame(0.025);
        let elements = runtime.elements();
        let menu = elements
            .iter()
            .find(|element| element.role == "menu")
            .expect("native context menu");
        let [x, y, width, height] = menu.rect;
        assert!(x >= 0.0 && y >= 0.0 && x + width <= 420.0 && y + height <= 580.0);
    }
}

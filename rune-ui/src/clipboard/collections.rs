use super::{Request, Shortcut, State as Picker, parsed};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub(super) struct Entry {
    pub id: String,
    pub label: String,
    pub value: String,
    pub masked: bool,
    pub totp: Option<Totp>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(super) struct Totp {
    pub secret: String,
    pub algorithm: String,
    pub digits: u32,
    pub period: u32,
}

impl Default for Totp {
    fn default() -> Self {
        Self {
            secret: String::new(),
            algorithm: "SHA1".into(),
            digits: 6,
            period: 30,
        }
    }
}

impl Entry {
    pub fn new(label: &str) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            label: label.into(),
            masked: matches!(label, "密码" | "安全码"),
            totp: (label == "TOTP").then(Totp::default),
            ..Self::default()
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Collection {
    pub id: String,
    pub name: String,
    pub items: Vec<Entry>,
    pub revision: u64,
    pub updated_by_device_id: String,
    pub favorite: bool,
    pub deleted: bool,
}

impl Collection {
    pub fn version(&self) -> Value {
        json!({"revision": self.revision, "deviceId": self.updated_by_device_id})
    }

    pub fn draft(&self) -> Draft {
        Draft {
            id: Some(self.id.clone()),
            base: self.version(),
            name: self.name.clone(),
            items: self.items.clone(),
        }
    }
}

#[derive(Clone, Debug, Default, Serialize)]
pub(super) struct Draft {
    pub id: Option<String>,
    pub base: Value,
    pub name: String,
    pub items: Vec<Entry>,
}

pub(super) const TEMPLATES: &[(&str, &[&str])] = &[
    ("空白集合", &[]),
    ("账号", &["用户名", "密码", "TOTP"]),
    ("收件地址", &["收件人", "电话", "详细地址"]),
    ("银行卡", &["卡号", "有效期", "安全码"]),
    ("开票资料", &["公司名称", "税号", "地址", "开户行", "账号"]),
];

#[derive(Debug, Default)]
pub(super) struct Capture {
    pub ids: Vec<u64>,
    pub items: Vec<Entry>,
    pub append: bool,
    pub query: String,
    pub selected: Option<String>,
    pub selected_version: Value,
    pub loading: bool,
}

#[derive(Debug, Default)]
pub(super) struct State {
    pub records: Vec<Collection>,
    pending_records: Vec<Collection>,
    loading: bool,
    pub pinned: HashSet<String>,
    pub expanded: Option<String>,
    pub selected: Option<String>,
    pub revealed: HashSet<String>,
    pub otp: HashMap<String, Value>,
    used: HashMap<String, Instant>,
    pub draft: Option<Draft>,
    pub original_draft: Value,
    pub discard: bool,
    pub pending_type: Option<String>,
    pub templates: Option<usize>,
    pub sync: bool,
    pub sync_status: Value,
    pub removing: Option<String>,
    pub capture: Option<Capture>,
    pub busy: bool,
    pub error: String,
    pub menu: Option<String>,
    last_refresh: Option<Instant>,
    last_otp: Option<Instant>,
}

#[derive(Debug)]
pub(super) enum Reply {
    List,
    Pins(String),
    Save { appended: bool, capture: bool },
    Mutation,
    Capture(Vec<u64>),
    Value(String, String),
    Use(String, String, bool),
    Sync,
}

impl State {
    pub fn reset_session(&mut self) {
        let used = std::mem::take(&mut self.used);
        *self = Self {
            used,
            ..Self::default()
        };
    }

    pub fn visible(&self, search: &str) -> Vec<&Collection> {
        let query = search.trim().to_lowercase();
        let mut visible: Vec<_> = self
            .records
            .iter()
            .filter(|row| {
                !row.deleted
                    && (row.name.to_lowercase().contains(&query)
                        || row.items.iter().any(|entry| {
                            entry.label.to_lowercase().contains(&query)
                                || (!entry.masked
                                    && entry.totp.is_none()
                                    && entry.value.to_lowercase().contains(&query))
                        }))
            })
            .collect();
        visible.sort_by(|a, b| {
            self.pinned
                .contains(&b.id)
                .cmp(&self.pinned.contains(&a.id))
                .then_with(|| b.favorite.cmp(&a.favorite))
                .then_with(|| self.used.get(&b.id).cmp(&self.used.get(&a.id)))
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        visible
    }

    pub fn loading(&self) -> bool {
        self.loading && self.records.is_empty()
    }

    pub fn change_draft(&mut self, draft: Draft) {
        self.original_draft = serde_json::to_value(&draft).unwrap_or_default();
        self.draft = Some(draft);
        self.templates = None;
        self.discard = false;
        self.pending_type = None;
        self.revealed.clear();
        self.error.clear();
    }
}

impl Picker {
    pub(super) fn edit_collection_draft(&mut self, draft: Draft) {
        self.inputs.retain(|key, _| !key.starts_with("collection-"));
        self.collection.change_draft(draft);
    }

    pub(super) fn collection_request(&mut self, response: Reply, request: Value) {
        self.request(
            Request::Collection(response),
            "collection_request",
            json!({ "request": request }),
        );
    }

    pub(super) fn refresh_collections(&mut self) {
        if !self.collection.loading {
            self.collection.last_refresh = Some(Instant::now());
            self.collection.loading = true;
            self.collection.pending_records.clear();
            self.collection_request(Reply::List, json!({ "type": "list", "after": "" }));
        }
    }

    pub(super) fn collection_pins(&mut self) {
        if let Some(target) = &self.target {
            self.collection_request(
                Reply::Pins(target.id.clone()),
                json!({ "type": "appPins", "app_id": target.id }),
            );
        } else {
            self.collection.pinned.clear();
        }
    }

    pub(super) fn collection_mutate(&mut self, request: Value) {
        if self.collection.busy {
            return;
        }
        self.collection.busy = true;
        self.collection.error.clear();
        self.collection_request(Reply::Mutation, request);
    }

    pub(super) fn capture_collection(&mut self, ids: Vec<u64>, append: bool) {
        if ids.is_empty() || ids.len() > 64 || self.collection.capture.is_some() {
            return;
        }
        self.collection.error.clear();
        self.collection.capture = Some(Capture {
            ids: ids.clone(),
            append,
            loading: true,
            ..Capture::default()
        });
        self.collection_request(
            Reply::Capture(ids.clone()),
            json!({"type": "fromHistory", "ids": ids}),
        );
        self.refresh_collections();
    }

    pub(super) fn collection_open(&mut self, id: &str) {
        let collection = &mut self.collection;
        collection.expanded = if collection.expanded.as_deref() == Some(id) {
            None
        } else {
            Some(id.into())
        };
        collection.selected = collection
            .records
            .iter()
            .find(|record| Some(&record.id) == collection.expanded.as_ref())
            .and_then(|record| record.items.first().map(|item| item.id.clone()));
        collection.revealed.clear();
        collection.otp.clear();
        collection.last_otp = None;
        self.collection_tick();
    }

    pub(super) fn collection_template(&mut self) {
        let index = self.collection.templates.unwrap_or_default();
        if let Some((title, labels)) = TEMPLATES.get(index) {
            self.edit_collection_draft(Draft {
                name: if index == 0 {
                    String::new()
                } else {
                    (*title).into()
                },
                items: labels.iter().map(|label| Entry::new(label)).collect(),
                ..Draft::default()
            });
        }
    }

    pub(super) fn collection_save(&mut self, append: bool) {
        if self.collection.busy {
            return;
        }
        let capture = self.collection.capture.is_some();
        let draft = if append {
            let Some(capture) = &self.collection.capture else {
                return;
            };
            let Some(destination) = capture.selected.as_ref().and_then(|id| {
                self.collection
                    .records
                    .iter()
                    .find(|row| !row.deleted && row.id == *id)
            }) else {
                return;
            };
            if destination.version() != capture.selected_version {
                self.collection.error = self.tr("目标集合已更新或删除，内容已保留，请重新选择集合并确认。",
                    "The target collection changed or was deleted. Your text is preserved. Select a collection again.").into();
                if let Some(capture) = &mut self.collection.capture {
                    capture.selected = None;
                }
                return;
            }
            let mut draft = destination.draft();
            draft.base = capture.selected_version.clone();
            draft.items.extend(capture.items.clone());
            draft
        } else {
            let Some(draft) = self.collection.draft.clone() else {
                return;
            };
            draft
        };
        if draft.name.trim().is_empty() || draft.items.is_empty() || draft.items.len() > 64 {
            return;
        }
        self.collection.error.clear();
        self.collection.busy = true;
        self.collection_request(
            Reply::Save {
                appended: append,
                capture,
            },
            json!({ "type": "save", "draft": draft }),
        );
    }

    pub(super) fn collection_use(&mut self, id: String, item: String, paste: bool) {
        if self.collection.busy {
            return;
        }
        self.collection.error.clear();
        self.collection.busy = true;
        self.collection_request(
            Reply::Use(id.clone(), item.clone(), paste),
            json!({ "type": "use", "id": id, "item": item, "paste": paste }),
        );
    }

    pub(super) fn collection_close_page(&mut self) -> bool {
        if self.collection.busy || self.collection.pending_type.take().is_some() {
            return true;
        }
        if self.collection.draft.is_some()
            && !self.collection.discard
            && serde_json::to_value(&self.collection.draft).ok().as_ref()
                != Some(&self.collection.original_draft)
        {
            self.collection.discard = true;
            return true;
        }
        if self.collection.draft.take().is_some() {
            self.collection.discard = false;
            if self
                .collection
                .capture
                .as_ref()
                .is_some_and(|capture| !capture.append)
            {
                self.collection.capture = None;
            }
            return true;
        }
        if self.collection.capture.take().is_some()
            || self.collection.templates.take().is_some()
            || self.collection.removing.take().is_some()
            || self.collection.menu.take().is_some()
        {
            return true;
        }
        if self.collection.sync {
            self.collection.sync = false;
            return true;
        }
        if self.collection.expanded.take().is_some() {
            self.collection.revealed.clear();
            self.collection.otp.clear();
            return true;
        }
        false
    }

    pub(super) fn collection_key(&mut self, event: &Shortcut) -> bool {
        let Some(row) = self
            .collection
            .expanded
            .as_ref()
            .and_then(|id| self.collection.records.iter().find(|row| &row.id == id))
        else {
            return false;
        };
        let index = row
            .items
            .iter()
            .position(|entry| Some(&entry.id) == self.collection.selected.as_ref())
            .unwrap_or_default();
        match event.key.as_str() {
            "ArrowDown" => {
                self.collection.selected = row
                    .items
                    .get((index + 1).min(row.items.len().saturating_sub(1)))
                    .map(|entry| entry.id.clone())
            }
            "ArrowUp" => {
                self.collection.selected = row
                    .items
                    .get(index.saturating_sub(1))
                    .map(|entry| entry.id.clone())
            }
            "Enter" => {
                if !event.repeat
                    && let Some(entry) = row.items.get(index)
                {
                    self.collection_use(row.id.clone(), entry.id.clone(), true);
                }
            }
            _ => return false,
        }
        true
    }

    pub(super) fn collection_tick(&mut self) {
        if self.filter != super::Filter::Collections && self.collection.capture.is_none() {
            return;
        }
        let now = Instant::now();
        if self
            .collection
            .last_refresh
            .is_none_or(|last| now.duration_since(last) > Duration::from_secs(3))
        {
            self.refresh_collections();
        }
        if self
            .collection
            .last_otp
            .is_some_and(|last| now.duration_since(last) < Duration::from_secs(1))
        {
            return;
        }
        self.collection.last_otp = Some(now);
        let entries = self
            .collection
            .expanded
            .as_ref()
            .and_then(|id| self.collection.records.iter().find(|row| &row.id == id))
            .map(|row| {
                (
                    row.id.clone(),
                    row.items
                        .iter()
                        .filter(|item| item.totp.is_some())
                        .map(|item| item.id.clone())
                        .collect::<Vec<_>>(),
                )
            });
        if let Some((id, entries)) = entries {
            for item in entries {
                self.collection_request(
                    Reply::Value(id.clone(), item.clone()),
                    json!({"type": "value", "id": id, "item": item}),
                );
            }
        }
    }

    pub(super) fn collection_reply(&mut self, reply: Reply, result: Result<Value, String>) {
        match reply {
            Reply::Save { .. } | Reply::Mutation | Reply::Use(..) => self.collection.busy = false,
            _ => {}
        }
        let value = match result {
            Ok(value) => value,
            Err(error) => {
                match reply {
                    Reply::List => self.collection.loading = false,
                    Reply::Capture(ids) => {
                        if let Some(capture) = &mut self.collection.capture
                            && capture.ids == ids
                        {
                            capture.loading = false;
                        }
                    }
                    Reply::Value(..) | Reply::Pins(_) => return,
                    Reply::Save { appended: true, .. } => {
                        if let Some(capture) = &mut self.collection.capture {
                            capture.selected = None;
                        }
                        self.refresh_collections();
                    }
                    _ => {}
                }
                self.collection.error = if error.contains("COLLECTION_STALE") {
                    self.tr("目标集合已更新或删除，内容已保留，请重新选择集合并确认。",
                        "The target collection changed or was deleted. Your text is preserved. Select a collection again.").into()
                } else {
                    error
                };
                return;
            }
        };
        match reply {
            Reply::List => {
                let page: Vec<Collection> = parsed(value["records"].clone());
                self.collection.sync_status = value;
                let after = page.last().map(|row| row.id.clone());
                self.collection.pending_records.extend(page);
                if let Some(after) = after
                    && self.collection.pending_records.len() < 10000
                {
                    self.collection_request(Reply::List, json!({ "type": "list", "after": after }));
                } else {
                    self.collection.records = std::mem::take(&mut self.collection.pending_records);
                    self.collection.loading = false;
                }
            }
            Reply::Pins(app_id) => {
                if self.target.as_ref().is_some_and(|app| app.id == app_id) {
                    self.collection.pinned = parsed::<Vec<String>>(value["pinnedIds"].clone())
                        .into_iter()
                        .collect();
                }
            }
            Reply::Save { appended, capture } => {
                let saved: Option<Collection> = parsed(value["saved"].clone());
                if let Some(saved) = saved {
                    self.collection.draft = None;
                    self.collection.capture = None;
                    self.collection.discard = false;
                    if capture && !appended {
                        self.filter = super::Filter::Collections;
                        self.search.clear();
                        self.inputs.remove(super::SEARCH_KEY);
                        self.multi.clear();
                    }
                    if !appended {
                        self.collection.expanded = Some(saved.id.clone());
                    }
                    self.notice = if appended {
                        format!("已添加到 {}", saved.name)
                    } else {
                        "集合已保存".into()
                    };
                    self.notice_until = Some(Instant::now() + Duration::from_millis(3500));
                    self.refresh_collections();
                }
            }
            Reply::Mutation => {
                self.collection.removing = None;
                self.refresh_collections();
                self.collection_pins();
            }
            Reply::Capture(ids) => {
                if let Some(capture) = &mut self.collection.capture
                    && capture.ids == ids
                {
                    capture.loading = false;
                    capture.items = parsed(value["items"].clone());
                    if !capture.append && !capture.items.is_empty() {
                        let draft = Draft {
                            items: capture.items.clone(),
                            ..Draft::default()
                        };
                        self.edit_collection_draft(draft);
                    }
                }
            }
            Reply::Value(id, item) => {
                if self.collection.expanded.as_ref() == Some(&id) && !value["value"].is_null() {
                    self.collection.otp.insert(item, value["value"].clone());
                }
            }
            Reply::Use(id, item, _paste) => {
                self.collection.selected = Some(item);
                self.collection.used.insert(id, Instant::now());
            }
            Reply::Sync => self.collection.sync_status = value,
        }
    }
}

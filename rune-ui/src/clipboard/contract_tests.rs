use super::*;
use crate::protocol::Request as HostRequest;
use std::sync::mpsc::{self, Receiver};

fn picker() -> (State, Receiver<HostRequest>) {
    let (tx, rx) = mpsc::channel();
    let state = State {
        host: Host {
            label: "clipboard".into(),
            requests: Some(tx),
            ..Host::default()
        },
        visible: true,
        language: "enUs".into(),
        ..State::default()
    };
    (state, rx)
}

fn call(requests: &Receiver<HostRequest>, name: &str) -> (String, Value) {
    requests
        .try_iter()
        .find_map(|request| match request {
            HostRequest::Call {
                tag, command, args, ..
            } if command == name => Some((tag, args)),
            _ => None,
        })
        .unwrap_or_else(|| panic!("missing {name} call"))
}

fn item(id: u64) -> Value {
    json!({
        "id": id,
        "kind": "text",
        "preview": format!("Record {id}"),
        "sourceApp": "Notes",
        "firstCapturedAtMs": 1_700_000_000_000_u64 + id,
        "capturedAtMs": 1_700_000_000_000_u64 + id,
        "updatedAtMs": 1_700_000_000_000_u64 + id,
        "sizeBytes": 8,
        "characterCount": 8,
        "itemCount": 1,
        "width": null,
        "height": null,
        "sensitive": false,
        "favorite": false,
        "labels": [],
        "available": true,
        "syncId": format!("record-{id}"),
        "sourceDeviceName": null,
        "textSyntax": "plain",
    })
}

fn cursor(id: u64) -> Value {
    json!({"id": id, "sortAtMs": 1_700_000_000_000_u64 + id})
}

fn page(revision: u64, ids: &[u64], next: Option<u64>, total: Option<u64>) -> Value {
    json!({
        "revision": revision,
        "entries": ids.iter().copied().map(item).collect::<Vec<_>>(),
        "nextCursor": next.map(cursor),
        "totalCount": total,
    })
}

fn ids(state: &State) -> Vec<u64> {
    state.rows().iter().map(|item| item.id).collect()
}

#[test]
fn a_draft_query_cannot_reuse_the_previous_cursor_or_accept_its_reply() {
    let (mut state, requests) = picker();
    state.load(false, false);
    let (first, _) = call(&requests, "clipboard_history");
    state.reply(first, Ok(page(1, &[6, 5], Some(5), Some(6))));
    state.load_older();
    let (obsolete, args) = call(&requests, "clipboard_history");
    assert_eq!(args["cursor"], cursor(5));

    state.query("合同".into());
    state.load_older();
    state.load(false, true);
    assert!(requests.try_recv().is_err());
    state.reply(obsolete, Ok(page(1, &[4, 3], Some(3), None)));
    assert_eq!(ids(&state), vec![6, 5]);

    assert!(state.apply_search(Instant::now() + SEARCH_DEBOUNCE));
    let (search, args) = call(&requests, "clipboard_history");
    assert_eq!(args["search"], "合同");
    assert!(args["cursor"].is_null());
    state.reply(search, Ok(page(2, &[106], None, Some(1))));
    assert_eq!(ids(&state), vec![106]);
    assert_eq!(state.total, Some(1));
}

#[test]
fn refreshing_the_loaded_range_stages_pages_and_keeps_the_visible_anchor() {
    let (mut state, requests) = picker();
    state.items = (1..=65)
        .rev()
        .map(|id| decode_reply(item(id)).unwrap())
        .collect();
    state.total = Some(65);
    state.selected = Some(20);
    state.multi = vec![20, 7];
    state.scroll = state.row_start(20).unwrap() + 13.0;
    let old = ids(&state);

    state.load(false, true);
    let (first, _) = call(&requests, "clipboard_history");
    let updated: Vec<_> = (7..=66).rev().collect();
    state.reply(first, Ok(page(2, &updated, Some(7), Some(66))));
    assert_eq!(ids(&state), old);
    assert_eq!(state.multi, [20, 7]);
    let (second, args) = call(&requests, "clipboard_history");
    assert_eq!(args["cursor"], cursor(7));
    state.reply(second, Ok(page(2, &[6, 5, 4, 3, 2, 1], None, None)));
    assert_eq!(ids(&state), (1..=66).rev().collect::<Vec<_>>());
    assert_eq!(state.total, Some(66));
    assert_eq!(state.scroll, state.row_start(20).unwrap() + 13.0);
    assert_eq!(state.multi, [20, 7]);
}

#[test]
fn keyboard_moves_to_the_next_page_and_a_repeated_cursor_stops_paging() {
    let (mut state, requests) = picker();
    state.load(false, false);
    let (first, _) = call(&requests, "clipboard_history");
    state.reply(first, Ok(page(8, &[4, 3], Some(3), Some(4))));
    state.selected = Some(3);
    state.move_selection(1);
    let (next, args) = call(&requests, "clipboard_history");
    assert_eq!(args["cursor"], cursor(3));
    state.reply(next, Ok(page(8, &[3, 2, 1], Some(3), None)));
    assert_eq!(ids(&state), [4, 3, 2, 1]);
    assert_eq!(state.selected, Some(2));
    assert_eq!(state.total, Some(4));
    assert!(state.cursor.is_none());
}

#[test]
fn nearby_refresh_queries_the_visible_record_and_preserves_its_offset() {
    let (mut state, requests) = picker();
    state.search = "invoice".into();
    state.load_timeline(TimelineRequest::Around, Some(40));
    let (open, args) = call(&requests, "clipboard_timeline");
    assert_eq!(args["position"], json!({"type": "around", "id": 40}));
    let timeline = |revision, rows: &[u64], anchor| {
        json!({
            "revision": revision, "entries": rows.iter().copied().map(item).collect::<Vec<_>>(),
            "anchor": cursor(anchor), "olderCursor": cursor(30), "newerCursor": cursor(50), "totalCount": 99,
        })
    };
    state.reply(open, Ok(timeline(12, &[50, 40, 30], 40)));
    state.scroll = state.row_start(30).unwrap() + 11.0;
    state.load_timeline(TimelineRequest::Refresh, None);
    let (refresh, args) = call(&requests, "clipboard_timeline");
    assert_eq!(args["position"], json!({"type":"around", "id":30}));
    state.reply(refresh, Ok(timeline(13, &[40, 30, 20], 30)));
    assert_eq!(state.scroll, state.row_start(30).unwrap() + 11.0);
    assert_eq!(state.nearby.as_ref().unwrap().anchor.id, 40);
    assert_eq!(state.selected, Some(40));
    assert_eq!(state.history_revision, 13);
}

#[test]
fn format_switch_rejects_old_blitz_selection_and_copies_exact_limited_source() {
    let (mut state, requests) = picker();
    let mut html = item(11);
    html["kind"] = json!("html");
    state.items.push(decode_reply(html).unwrap());
    state.open_preview(11);
    let (preview, args) = call(&requests, "clipboard_text_preview");
    assert_eq!(args, json!({"id":11,"format":null}));
    state.reply(preview, Ok(json!({
        "source": "<b>Previous</b>", "format": "html", "safeHtml": "<b>Previous</b>", "renderLimited": false,
    })));
    let previous_serial = state.preview.as_ref().unwrap().serial;
    let previous_tag = state.html_preview_tag(previous_serial);
    let frame = crate::Preview {
        pixels: rune::Pixels::from_rgba(1, 1, vec![0, 0, 0, 0]),
        width: 1.0,
        height: 1.0,
        selection: Some("Previous".into()),
    };
    state.rendered(previous_tag.clone(), Ok(frame.clone()));
    assert!(state.preview_pixels.is_some());

    state.preview_format("markdown");
    let (converted, args) = call(&requests, "clipboard_text_preview");
    assert_eq!(args, json!({"id":11,"format":"markdown"}));
    let source = "# Markdown\r\n完整源文本\r\n";
    state.reply(
        converted,
        Ok(json!({"source":source,"format":"markdown","safeHtml":null,"renderLimited":true})),
    );
    state.rendered(previous_tag, Ok(frame));
    assert!(state.preview_pixels.is_none());
    assert!(state.preview.as_ref().unwrap().selection.is_empty());
    view::preview_action(&mut state, 11, false);
    let (_, args) = call(&requests, "clipboard_copy_text");
    assert_eq!(args["content"], source);
}

#[test]
fn a_deleted_label_cannot_be_restored_by_a_stale_catalog_reply() {
    let (mut state, requests) = picker();
    let removed = json!([{"id":"work","name":"Work","color":"#123456"}]);
    state.labels = decode_reply(removed.clone()).unwrap();
    state.label = Some("work".into());
    state.query_labels();
    let (old, _) = call(&requests, "clipboard_labels");
    state.query_labels();
    let (current, _) = call(&requests, "clipboard_labels");
    state.reply(current, Ok(json!([])));
    assert_eq!(state.label, None);
    let (_, args) = call(&requests, "clipboard_history");
    assert_eq!(args["labelIds"], json!([]));
    state.reply(old, Ok(removed));
    assert!(state.labels.is_empty());
}

#[test]
fn transfer_events_refresh_paired_destinations_and_ignore_older_snapshots() {
    let (mut state, _) = picker();
    state.event(
        "transfer-state",
        json!({"revision":7,"peers":[
            {"id":"paired","name":"Laptop","paired":true},
            {"id":"nearby","name":"Guest","paired":false},
        ]}),
    );
    state.transfer_state(json!({"revision":6,"peers":[]}));
    let files = Item {
        kind: Kind::Files,
        ..Item::default()
    };
    let menu = state.menu_entries(MenuPage::Send, &files);
    assert_eq!(menu.len(), 1);
    assert_eq!(menu[0].label, "Laptop");
}

#[test]
fn continuous_paste_passes_selection_order_and_exact_record_previews() {
    let (mut state, requests) = picker();
    state.items = [7, 9, 11]
        .into_iter()
        .map(|id| decode_reply(item(id)).unwrap())
        .collect();
    state.multi = vec![11, 7, 9];
    state.continuous();
    let (tag, args) = call(&requests, "clipboard_start_continuous_paste");
    assert_eq!(
        args["items"],
        json!([
            {"id":11,"preview":"Record 11"},
            {"id":7,"preview":"Record 7"},
            {"id":9,"preview":"Record 9"},
        ])
    );
    state.reply(tag, Ok(Value::Null));
    assert!(state.multi.is_empty());
}

#[test]
fn windows_navigation_space_ignores_repeats_and_stale_sessions() {
    let (mut state, _requests) = picker();
    state.items = vec![decode_reply(item(1)).unwrap()];
    state.selected = Some(1);
    state.navigation_generation = 7;
    let space = |state: &mut State, generation: u64, repeat: bool| {
        state.event(
            "clipboard-navigation-key",
            json!({"key":" ", "code":"Space", "generation":generation, "repeat":repeat}),
        );
    };
    space(&mut state, 6, false);
    assert!(state.preview.is_none());
    space(&mut state, 7, false);
    space(&mut state, 7, true);
    assert_eq!(state.preview.as_ref().unwrap().item.id, 1);
    space(&mut state, 7, false);
    assert!(state.preview.is_none());
    assert!(state.visible);
    state.event("clipboard-navigation-paused", Value::Null);
    space(&mut state, 7, false);
    assert!(state.preview.is_none());
}

#[test]
fn empty_search_space_previews_and_navigation_ignores_late_results() {
    let (mut s, requests) = picker();
    s.items = (1..=3).map(|id| decode_reply(item(id)).unwrap()).collect();
    s.selected = Some(1);
    s.keyboard_search = true;
    let press = |s: &mut State, key: &str| {
        s.handle_shortcut(
            Shortcut {
                key: key.into(),
                ..Default::default()
            },
            None,
            false,
        )
    };
    s.search = "two".into();
    assert!(!press(&mut s, " "));
    s.search.clear();
    assert!(press(&mut s, " "));
    let (old, _) = call(&requests, "clipboard_text_preview");
    assert!(press(&mut s, "ArrowDown"));
    let (new, args) = call(&requests, "clipboard_text_preview");
    assert_eq!(args["id"], 2);
    s.reply(old, Ok(json!({"source":"old","format":"text"})));
    assert!(s.preview.as_ref().unwrap().loading);
    s.reply(
        new,
        Ok(json!({"source":"new","format":"text","renderLimited":true})),
    );
    assert_eq!(
        s.preview.as_ref().unwrap().text.as_ref().unwrap().source,
        "new"
    );
    s.select(3, false);
    assert_eq!(s.preview.as_ref().unwrap().item.id, 3);
    assert!(press(&mut s, "ArrowUp"));
    assert_eq!(s.preview.as_ref().unwrap().item.id, 2);
    assert!(press(&mut s, "Escape"));
    assert!(s.preview.is_none());
    assert!(s.visible);
    assert_eq!(s.selected, Some(2));
    assert!(press(&mut s, " "));
    assert!(press(&mut s, " "));
    assert!(s.preview.is_none());
}

#[test]
fn standalone_file_history_skips_nearby_transfer_on_open_and_menu() {
    let (mut state, requests) = picker();
    state.host.product = crate::Product::Clipboard;
    state.shown(json!({}));
    let mut file: Item = decode_reply(item(1)).unwrap();
    file.kind = Kind::Files;
    state.items = vec![file];
    state.open_menu(1, 30., 40.);
    assert!(
        !state
            .menu_entries(MenuPage::Root, &state.items[0])
            .iter()
            .any(|entry| matches!(entry.action, Some(Action::Submenu(MenuPage::Send))))
    );
    assert!(!requests.try_iter().any(|request| matches!(request,
        HostRequest::Call { command, .. } if command == "get_transfer_state")));
}

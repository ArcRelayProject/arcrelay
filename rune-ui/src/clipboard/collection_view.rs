use super::{
    State,
    collections::{Capture, Collection, Draft, Entry, Reply, TEMPLATES, Totp},
    icons::icon,
    view::{Palette, button, edit_field, field, icon_button, label},
};
use crate::motion::MotionExt;
use rune::{El, ScrollSpec, col, el, row};
use serde_json::json;

pub(super) fn view(s: &State, p: Palette) -> El {
    if let Some(draft) = &s.collection.draft {
        return editor(s, p, draft).key("collection-editor").fold_in();
    }
    if let Some(capture) = &s.collection.capture {
        return capture_view(s, p, capture)
            .key("collection-capture")
            .fold_in();
    }
    if let Some(template) = s.collection.templates {
        return templates(s, p, template)
            .key("collection-templates")
            .fold_in();
    }
    if s.collection.sync {
        return sync(s, p).key("collection-sync").fold_in();
    }
    list(s, p).transition(rune::Transition::none())
}

fn shell(p: Palette) -> El {
    col().w_full().grow(1.0).min_h(0.0).fill(p.surface)
}

fn top(s: &State, p: Palette, title: &str) -> El {
    row()
        .w_full()
        .h(57.0)
        .px(12.0)
        .center_y()
        .gap(8.0)
        .window_drag_only()
        .border_sides([0.0, 0.0, 1.0, 0.0], p.border)
        .child(icon_button(
            p,
            "back",
            s.tr("返回", "Back"),
            34.0,
            22.0,
            |s| {
                s.collection_close_page();
            },
        ))
        .child(label(title, 16.0, 650.0, p.text).grow(1.0))
        .child(icon_button(
            p,
            "close",
            s.tr("关闭", "Close"),
            34.0,
            22.0,
            |s| {
                s.collection_close_page();
            },
        ))
}

fn body() -> El {
    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .padding(14.0)
        .gap(10.0)
        .scroll(ScrollSpec::default())
}

fn bottom(p: Palette) -> El {
    row()
        .w_full()
        .h(55.0)
        .px(14.0)
        .gap(8.0)
        .center_y()
        .fill(p.soft)
        .border_sides([1.0, 0.0, 0.0, 0.0], p.border)
}

fn error(s: &State, p: Palette) -> El {
    if s.collection.error.is_empty() {
        el().size(0.0, 0.0)
    } else {
        label(&s.collection.error, 12.0, 550.0, p.danger)
            .w_full()
            .padding(9.0)
            .radius(8.0)
            .fill(p.danger_soft)
            .wrap()
    }
}

fn list(s: &State, p: Palette) -> El {
    let state = &s.collection;
    let rows = state.visible(&s.search);
    let count = rows.len();
    let mut cards = body().key("clipboard-collection-list");
    if !state.error.is_empty() {
        cards = cards.child(error(s, p));
    }
    if let Some(id) = &state.removing
        && let Some(record) = state.records.iter().find(|record| &record.id == id)
    {
        let id = id.clone();
        let base = record.version();
        cards = cards.child(
            col()
                .w_full()
                .padding(10.0)
                .gap(6.0)
                .radius(9.0)
                .fill(p.danger_soft)
                .child(label(
                    format!(
                        "{} · {}",
                        s.tr("删除集合", "Delete Collection"),
                        record.name
                    ),
                    13.0,
                    650.0,
                    p.danger,
                ))
                .child(
                    row()
                        .w_full()
                        .justify_end()
                        .gap(6.0)
                        .child(button(p, s.tr("取消", "Cancel"), false, true, |s| {
                            s.collection.removing = None
                        }))
                        .child(button(
                            p,
                            s.tr("删除", "Delete"),
                            true,
                            !state.busy,
                            move |s| {
                                s.collection_mutate(
                                    json!({ "type": "remove", "id": id, "base": base }),
                                )
                            },
                        )),
                ),
        );
    }
    if rows.is_empty() {
        let caption = if state.loading() {
            s.tr("正在读取集合…", "Loading collections…")
        } else if !s.search.trim().is_empty() {
            s.tr("没有匹配的集合", "No matching collections")
        } else {
            s.tr("还没有集合", "No collections yet")
        };
        cards = cards.child(
            col()
                .w_full()
                .h(210.0)
                .center()
                .gap(8.0)
                .child(icon("collection", 30.0, p.muted))
                .child(label(caption, 14.0, 600.0, p.secondary)),
        );
    }
    for record in rows {
        cards = cards.child(collection_card(s, p, record));
    }
    shell(p).child(cards).child(
        bottom(p)
            .justify_between()
            .child(icon_button(
                p,
                "sync",
                s.tr("集合同步", "Collection Sync"),
                34.0,
                20.0,
                |s| {
                    s.collection.sync = true;
                    s.collection_request(Reply::Sync, json!({"type": "sync", "id": ""}));
                    s.refresh_collections();
                },
            ))
            .child(label(
                if s.tr("zh", "en") == "zh" {
                    format!(
                        "{} {count} 个集合",
                        if s.search.is_empty() { "共" } else { "找到" }
                    )
                } else {
                    format!("{count} collections")
                },
                13.0,
                620.0,
                p.text,
            ))
            .child(button(
                p,
                s.tr("新建集合", "New Collection"),
                true,
                !state.busy,
                |s| {
                    s.collection.templates = Some(0);
                    s.collection.error.clear();
                },
            )),
    )
}

fn collection_card(s: &State, p: Palette, record: &Collection) -> El {
    let state = &s.collection;
    let expanded = state.expanded.as_ref() == Some(&record.id);
    let pinned = state.pinned.contains(&record.id);
    let id = record.id.clone();
    let favorite_id = id.clone();
    let more_id = id.clone();
    let favorite = record.favorite;
    let draft = record.draft();
    let mut tools = row()
        .w_full()
        .px(10.0)
        .pb(6.0)
        .center_y()
        .gap(3.0)
        .child(label(
            format!(
                "{} {}",
                record.items.len(),
                s.tr("项 · 已保存", "items · Saved")
            ),
            11.0,
            500.0,
            p.muted,
        ))
        .child(el().grow(1.0));
    if pinned {
        tools = tools.child(icon("pin", 15.0, p.accent_strong));
    }
    tools = tools
        .child(icon_button(
            p,
            if favorite { "favorite" } else { "star" },
            if favorite {
                s.tr("取消收藏", "Remove Favorite")
            } else {
                s.tr("收藏", "Favorite")
            },
            26.0,
            16.0,
            move |s| {
                s.collection_mutate(
                    json!({"type": "favorite", "id": favorite_id, "favorite": !favorite}),
                );
            },
        ))
        .child(icon_button(
            p,
            "edit",
            s.tr("编辑", "Edit"),
            26.0,
            15.0,
            move |s| s.edit_collection_draft(draft.clone()),
        ))
        .child(icon_button(
            p,
            "sliders",
            s.tr("更多", "More"),
            26.0,
            16.0,
            move |s| {
                s.collection.menu = if s.collection.menu.as_ref() == Some(&more_id) {
                    None
                } else {
                    Some(more_id.clone())
                };
            },
        ));
    let menu_id = record.id.clone();
    let mut card = col()
        .key(format!("clipboard-collection-{}", record.id))
        .transition(rune::Transition::none())
        .w_full()
        .radius(10.0)
        .fill(p.raised)
        .border(
            1.0,
            if expanded {
                p.accent.alpha(0.62)
            } else {
                p.border
            },
        )
        .child(
            row()
                .w_full()
                .h(49.0)
                .center_y()
                .gap(8.0)
                .px(10.0)
                .child(
                    el().size(33.0, 33.0)
                        .center()
                        .radius(8.0)
                        .fill(p.accent_soft)
                        .child(icon("collection", 20.0, p.accent_strong)),
                )
                .child(
                    label(&record.name, 14.0, 650.0, p.text)
                        .grow(1.0)
                        .min_w(0.0)
                        .max_lines(1),
                )
                .child(
                    icon("right", 15.0, p.muted)
                        .rotate(if expanded {
                            std::f32::consts::FRAC_PI_2
                        } else {
                            0.0
                        })
                        .rotate_motion(rune::Spring::new(0.21, 0.08)),
                )
                .on_press(move |s: &mut State| s.collection_open(&id))
                .on_secondary_press(move |s: &mut State, _, _| {
                    s.collection.menu = Some(menu_id.clone())
                }),
        )
        .child(tools);
    if state.menu.as_ref() == Some(&record.id) {
        let mut menu = row().w_full().px(8.0).pb(7.0).gap(5.0).sheet_in();
        if let Some(app) = &s.target {
            let id = record.id.clone();
            let app = app.id.clone();
            menu = menu.child(button(
                p,
                if pinned {
                    s.tr("取消应用置顶", "Unpin for App")
                } else {
                    s.tr("在当前应用中置顶", "Pin for Current App")
                },
                false,
                !state.busy,
                move |s| {
                    s.collection.menu = None;
                    s.collection_mutate(
                        json!({"type": "setAppPin", "id": id, "app_id": app, "pinned": !pinned}),
                    );
                },
            ));
        }
        let id = record.id.clone();
        let sync_id = id.clone();
        card = card.child(
            menu.child(button(
                p,
                s.tr("同步状态", "Sync Status"),
                false,
                true,
                move |s| {
                    s.collection.sync = true;
                    s.collection.menu = None;
                    s.collection_request(Reply::Sync, json!({"type": "sync", "id": sync_id}));
                },
            ))
            .child(button(
                p,
                s.tr("删除", "Delete"),
                false,
                !state.busy,
                move |s| {
                    s.collection.menu = None;
                    s.collection.removing = Some(id.clone());
                },
            )),
        );
    }
    if expanded {
        let target = s
            .target
            .as_ref()
            .map_or(s.tr("当前应用", "Current app"), |app| app.name.as_str());
        let mut values = col()
            .key("collection-values")
            .fold_in()
            .instant_changes()
            .w_full()
            .gap(6.0)
            .padding(9.0)
            .fill(p.soft)
            .border_sides([1.0, 0.0, 0.0, 0.0], p.border)
            .child(label(
                format!("{} {target}", s.tr("插入到", "Insert into")),
                11.0,
                450.0,
                p.muted,
            ));
        for entry in &record.items {
            values = values.child(value_row(s, p, &record.id, entry));
        }
        card = card.child(values);
    }
    card
}

fn value_row(s: &State, p: Palette, record: &str, entry: &Entry) -> El {
    let state = &s.collection;
    let id = entry.id.clone();
    let select = id.clone();
    let reveal = id.clone();
    let target = record.to_owned();
    let reveal_active = state.revealed.contains(&entry.id);
    let selected = state.selected.as_ref() == Some(&entry.id);
    let value = if entry.totp.is_some() {
        state
            .otp
            .get(&entry.id)
            .and_then(|value| value["code"].as_str())
            .unwrap_or("——")
    } else if entry.masked && !reveal_active {
        "••••••••"
    } else {
        &entry.value
    };
    let mut line = row()
        .w_full()
        .min_h(43.0)
        .center_y()
        .gap(4.0)
        .px(7.0)
        .radius(8.0)
        .fill(if selected { p.accent_soft } else { p.raised })
        .border(
            1.0,
            if selected {
                p.accent.alpha(0.45)
            } else {
                p.border
            },
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .py(5.0)
                .child(label(&entry.label, 11.0, 600.0, p.secondary).max_lines(1))
                .child(label(value, 13.0, 500.0, p.text).max_lines(1))
                .on_press(move |s: &mut State| s.collection.selected = Some(select.clone())),
        );
    if entry.masked && entry.totp.is_none() {
        line = line.child(icon_button(
            p,
            if reveal_active { "eye-off" } else { "eye" },
            if reveal_active {
                s.tr("隐藏", "Hide")
            } else {
                s.tr("显示", "Show")
            },
            28.0,
            17.0,
            move |s| {
                if !s.collection.revealed.remove(&reveal) {
                    s.collection.revealed.insert(reveal.clone());
                }
            },
        ));
    }
    let copy = id.clone();
    let copy_target = target.clone();
    line.child(icon_button(
        p,
        "copy",
        s.tr("复制", "Copy"),
        28.0,
        16.0,
        move |s| s.collection_use(copy_target.clone(), copy.clone(), false),
    ))
    .child(icon_button(
        p,
        "insert",
        s.tr("插入", "Insert"),
        28.0,
        16.0,
        move |s| s.collection_use(target.clone(), id.clone(), true),
    ))
}

fn templates(s: &State, p: Palette, chosen: usize) -> El {
    let mut options = body()
        .child(label(
            s.tr("选择模板", "Choose a Template"),
            16.0,
            650.0,
            p.text,
        ))
        .child(label(
            s.tr(
                "选择一个模板，内容都可以自由调整。",
                "Choose a template and customize its fields.",
            ),
            12.0,
            450.0,
            p.muted,
        ));
    for (index, (title, fields)) in TEMPLATES.iter().enumerate() {
        options = options.child(
            row()
                .w_full()
                .min_h(53.0)
                .tint_motion()
                .center_y()
                .gap(9.0)
                .px(9.0)
                .radius(9.0)
                .fill(if chosen == index {
                    p.accent_soft
                } else {
                    p.raised
                })
                .border(
                    1.0,
                    if chosen == index {
                        p.accent.alpha(0.52)
                    } else {
                        p.border
                    },
                )
                .child(icon("collection", 19.0, p.accent_strong))
                .child(
                    col()
                        .grow(1.0)
                        .gap(4.0)
                        .child(label(s.tr(title, title), 13.0, 650.0, p.text))
                        .child(label(fields.join(" · "), 11.0, 450.0, p.secondary)),
                )
                .child(icon(
                    if chosen == index { "check" } else { "" },
                    16.0,
                    p.accent_strong,
                ))
                .on_press(move |s: &mut State| s.collection.templates = Some(index)),
        );
    }
    shell(p)
        .child(top(s, p, s.tr("新建集合", "New Collection")))
        .child(options)
        .child(bottom(p).justify_end().child(button(
            p,
            s.tr("继续编辑", "Continue"),
            true,
            true,
            State::collection_template,
        )))
}

fn editor(s: &State, p: Palette, draft: &Draft) -> El {
    let state = &s.collection;
    let from_capture = state.capture.is_some();
    let title = if from_capture {
        s.tr("保存为集合", "Save as Collection")
    } else if draft.id.is_some() {
        s.tr("编辑集合", "Edit Collection")
    } else {
        s.tr("新建集合", "New Collection")
    };
    let current = draft
        .id
        .as_ref()
        .and_then(|id| state.records.iter().find(|record| &record.id == id));
    let stale = draft.id.is_some()
        && current.is_none_or(|record| record.deleted || record.version() != draft.base);
    let mut fields = body();
    if state.discard {
        fields = fields.child(
            row()
                .w_full()
                .center_y()
                .gap(6.0)
                .padding(8.0)
                .radius(9.0)
                .fill(p.danger_soft)
                .child(
                    label(
                        s.tr("放弃未保存的修改？", "Discard unsaved changes?"),
                        12.0,
                        650.0,
                        p.danger,
                    )
                    .grow(1.0),
                )
                .child(button(
                    p,
                    s.tr("继续编辑", "Keep Editing"),
                    false,
                    true,
                    |s| s.collection.discard = false,
                ))
                .child(button(p, s.tr("放弃", "Discard"), true, true, |s| {
                    s.collection_close_page();
                })),
        );
    }
    if !state.error.is_empty() {
        fields = fields.child(error(s, p));
    }
    if stale {
        let reload = current
            .filter(|record| !record.deleted)
            .map(Collection::draft);
        fields = fields.child(
            row()
                .w_full()
                .padding(8.0)
                .center_y()
                .gap(6.0)
                .radius(9.0)
                .fill(p.danger_soft)
                .child(
                    label(
                        s.tr(
                            "集合已被修改或删除。",
                            "This collection changed or was deleted.",
                        ),
                        12.0,
                        550.0,
                        p.danger,
                    )
                    .grow(1.0)
                    .wrap(),
                )
                .child(button(
                    p,
                    s.tr("重新读取", "Reload"),
                    false,
                    reload.is_some(),
                    move |s| {
                        if let Some(draft) = reload.clone() {
                            s.edit_collection_draft(draft);
                        }
                    },
                )),
        );
    }
    fields = fields
        .child(label(
            s.tr("集合名称", "Collection Name"),
            12.0,
            650.0,
            p.text,
        ))
        .child(
            field(
                s,
                p,
                "collection-name",
                &draft.name,
                s.tr("输入集合名称", "Enter a collection name"),
                |s, name| {
                    if let Some(draft) = &mut s.collection.draft {
                        draft.name = name.chars().take(120).collect();
                    }
                },
            )
            .w_full()
            .h(36.0)
            .px(8.0)
            .border(1.0, p.border)
            .radius(8.0),
        )
        .child(
            row()
                .w_full()
                .center_y()
                .gap(6.0)
                .child(label(s.tr("内容项", "Items"), 13.0, 650.0, p.text))
                .child(label(draft.items.len().to_string(), 11.0, 550.0, p.muted)),
        );
    for (index, item) in draft.items.iter().enumerate() {
        fields = fields.child(editor_entry(s, p, item, index, draft.items.len()));
    }
    fields = fields.child(button(p, s.tr("添加内容项", "Add Item"), false, draft.items.len() < 64 && !state.busy, |s| {
        if let Some(draft) = &mut s.collection.draft { draft.items.push(Entry::new("内容")); }
    })).child(label(s.tr("集合更新不会改变系统剪贴板；主动复制按剪贴板设置同步。",
        "Collection updates leave the system clipboard alone. Copies follow the clipboard sync preferences."), 11.0, 450.0, p.muted).wrap());
    shell(p).child(top(s, p, title)).child(fields).child(
        bottom(p)
            .justify_end()
            .child(button(
                p,
                s.tr("取消", "Cancel"),
                false,
                !state.busy,
                |s| {
                    s.collection_close_page();
                },
            ))
            .child(button(
                p,
                s.tr("保存", "Save"),
                true,
                !stale && !state.busy && !draft.name.trim().is_empty() && !draft.items.is_empty(),
                |s| s.collection_save(false),
            )),
    )
}

#[derive(Clone)]
struct CollectionItemDrag(String);

fn move_item(s: &mut State, id: &str, target: usize) {
    if s.collection.busy {
        return;
    }
    if let Some(draft) = &mut s.collection.draft
        && let Some(source) = draft.items.iter().position(|entry| entry.id == id)
        && source != target
        && target < draft.items.len()
    {
        let entry = draft.items.remove(source);
        draft.items.insert(target, entry);
    }
}

fn apply_type(s: &mut State, id: &str) {
    if let Some(entry) = s
        .collection
        .draft
        .as_mut()
        .and_then(|draft| draft.items.iter_mut().find(|entry| entry.id == id))
    {
        entry.value.clear();
        entry.totp = if entry.totp.is_some() {
            None
        } else {
            Some(Totp::default())
        };
        s.inputs.remove(&format!("collection-value-{id}"));
        s.inputs.remove(&format!("collection-totp-{id}"));
    }
    s.collection.pending_type = None;
}

fn editor_entry(s: &State, p: Palette, entry: &Entry, index: usize, count: usize) -> El {
    let id = entry.id.as_str();
    let source_id = id.to_owned();
    let type_id = source_id.clone();
    let has_value = !entry.value.is_empty()
        || entry
            .totp
            .as_ref()
            .is_some_and(|totp| !totp.secret.is_empty());
    let dragger = el()
        .size(25.0, 30.0)
        .center()
        .radius(6.0)
        .hover(p.hover)
        .child(icon("drag", 20.0, p.muted))
        .focusable(true)
        .label(s.tr("拖动内容项", "Drag Item"))
        .help(s.tr(
            "拖动排序，或聚焦后按上下方向键",
            "Drag to reorder, or use the Up and Down arrow keys",
        ))
        .on_drag_payload(move |s: &State| {
            (!s.collection.busy)
                .then(|| rune::DragPayload::new(CollectionItemDrag(source_id.clone())))
        })
        .drag_preview_label(&entry.label)
        .on_key({
            let id = id.to_owned();
            move |s: &mut State, ev, _| {
                match ev.key {
                    rune::Key::Up if index > 0 => move_item(s, &id, index - 1),
                    rune::Key::Down if index + 1 < count => move_item(s, &id, index + 1),
                    _ => return false,
                }
                true
            }
        });
    let heading = row()
        .w_full()
        .center_y()
        .gap(5.0)
        .child(dragger)
        .child(
            field(
                s,
                p,
                format!("collection-label-{id}"),
                &entry.label,
                s.tr("内容项名称", "Item Name"),
                move |s, name| {
                    update(s, index, |entry| {
                        entry.label = name.chars().take(120).collect()
                    })
                },
            )
            .grow(1.0)
            .min_w(0.0)
            .h(28.0)
            .px(5.0)
            .border(1.0, p.border)
            .radius(6.0),
        )
        .child(
            button(
                p,
                if entry.totp.is_some() {
                    "TOTP"
                } else {
                    s.tr("文本", "Text")
                },
                false,
                !s.collection.busy,
                move |s| {
                    if has_value {
                        s.collection.pending_type = Some(type_id.clone());
                    } else {
                        apply_type(s, &type_id);
                    }
                },
            )
            .min_w(0.0)
            .h(28.0),
        )
        .child(icon_button(
            p,
            "delete",
            s.tr("删除", "Delete"),
            26.0,
            15.0,
            move |s| {
                if let Some(draft) = &mut s.collection.draft
                    && index < draft.items.len()
                {
                    draft.items.remove(index);
                }
            },
        ));
    let mut box_ = col()
        .key(format!("collection-item-{id}"))
        .w_full()
        .padding(8.0)
        .gap(6.0)
        .radius(9.0)
        .border(1.0, p.border)
        .fill(p.soft)
        .on_payload_drop_as(move |s: &mut State, source: &CollectionItemDrag, _, _| {
            move_item(s, &source.0, index)
        })
        .child(heading);
    if s.collection.pending_type.as_deref() == Some(id) {
        let id = id.to_owned();
        box_ = box_.child(
            row()
                .w_full()
                .center_y()
                .gap(6.0)
                .padding(5.0)
                .radius(6.0)
                .fill(p.danger_soft)
                .child(
                    label(
                        s.tr(
                            "切换类型将清空当前值。",
                            "Changing type clears the current value.",
                        ),
                        12.0,
                        550.0,
                        p.danger,
                    )
                    .grow(1.0)
                    .wrap(),
                )
                .child(button(p, s.tr("取消", "Cancel"), false, true, |s| {
                    s.collection.pending_type = None
                }))
                .child(button(
                    p,
                    s.tr("确认", "Confirm"),
                    true,
                    !s.collection.busy,
                    move |s| apply_type(s, &id),
                )),
        );
    }
    if let Some(totp) = &entry.totp {
        box_ = box_
            .child(
                field(
                    s,
                    p,
                    format!("collection-totp-{id}"),
                    &totp.secret,
                    s.tr("Base32 密钥", "Base32 Secret"),
                    move |s, value| {
                        update(s, index, |entry| {
                            if let Some(totp) = &mut entry.totp {
                                totp.secret = value;
                            }
                        })
                    },
                )
                .w_full()
                .h(33.0)
                .px(6.0)
                .border(1.0, p.border)
                .radius(6.0)
                .fill(p.raised),
            )
            .child(
                row()
                    .w_full()
                    .gap(5.0)
                    .children(["SHA1", "SHA256", "SHA512"].into_iter().map(|algorithm| {
                        button(p, algorithm, totp.algorithm == algorithm, true, move |s| {
                            update(s, index, |entry| {
                                if let Some(totp) = &mut entry.totp {
                                    totp.algorithm = algorithm.into();
                                }
                            })
                        })
                        .min_w(0.0)
                        .px(7.0)
                        .h(28.0)
                    }))
                    .child(
                        button(
                            p,
                            format!("{} {}", totp.digits, s.tr("位", "digits")),
                            false,
                            true,
                            move |s| {
                                update(s, index, |entry| {
                                    if let Some(totp) = &mut entry.totp {
                                        totp.digits = if totp.digits == 6 { 8 } else { 6 };
                                    }
                                })
                            },
                        )
                        .min_w(0.0)
                        .px(7.0)
                        .h(28.0),
                    )
                    .child(
                        field(
                            s,
                            p,
                            format!("collection-period-{id}"),
                            &totp.period.to_string(),
                            "30",
                            move |s, value| {
                                update(s, index, |entry| {
                                    if let Some(totp) = &mut entry.totp
                                        && let Ok(period) = value.parse()
                                    {
                                        totp.period = period;
                                    }
                                })
                            },
                        )
                        .w(48.0)
                        .h(28.0)
                        .px(4.0)
                        .border(1.0, p.border)
                        .radius(6.0)
                        .fill(p.raised),
                    ),
            );
    } else {
        let secure = entry.masked && !s.collection.revealed.contains(id);
        box_ = box_.child(
            edit_field(
                s,
                p,
                format!("collection-value-{id}"),
                &entry.value,
                s.tr("输入内容", "Enter content"),
                secure,
                move |s, value| update(s, index, |entry| entry.value = value),
            )
            .w_full()
            .min_h(48.0)
            .padding(7.0)
            .border(1.0, p.border)
            .radius(6.0)
            .fill(p.raised),
        );
    }
    let mut tools = row().w_full().center_y().gap(5.0);
    if entry.totp.is_none() {
        tools = tools.child(
            button(
                p,
                s.tr("隐藏内容", "Mask Value"),
                entry.masked,
                true,
                move |s| update(s, index, |entry| entry.masked = !entry.masked),
            )
            .min_w(0.0)
            .h(27.0),
        );
        if entry.masked {
            let reveal = entry.id.clone();
            let shown = s.collection.revealed.contains(&reveal);
            tools = tools.child(icon_button(
                p,
                if shown { "eye-off" } else { "eye" },
                if shown {
                    s.tr("隐藏", "Hide")
                } else {
                    s.tr("显示", "Show")
                },
                26.0,
                15.0,
                move |s| {
                    if !s.collection.revealed.remove(&reveal) {
                        s.collection.revealed.insert(reveal.clone());
                    }
                },
            ));
        }
    }
    box_.child(
        tools
            .child(el().grow(1.0))
            .child(
                button(p, "↑", false, index > 0, move |s| {
                    if let Some(draft) = &mut s.collection.draft
                        && index > 0
                        && index < draft.items.len()
                    {
                        draft.items.swap(index, index - 1);
                    }
                })
                .min_w(0.0)
                .h(27.0)
                .px(8.0),
            )
            .child(
                button(p, "↓", false, index + 1 < count, move |s| {
                    if let Some(draft) = &mut s.collection.draft
                        && index + 1 < draft.items.len()
                    {
                        draft.items.swap(index, index + 1);
                    }
                })
                .min_w(0.0)
                .h(27.0)
                .px(8.0),
            ),
    )
}

fn update(s: &mut State, index: usize, action: impl FnOnce(&mut Entry)) {
    if let Some(entry) = s
        .collection
        .draft
        .as_mut()
        .and_then(|draft| draft.items.get_mut(index))
    {
        action(entry);
    }
}

fn capture_view(s: &State, p: Palette, capture: &Capture) -> El {
    let destination = capture.selected.as_ref().and_then(|id| {
        s.collection
            .records
            .iter()
            .find(|record| !record.deleted && &record.id == id)
    });
    let stale = capture.selected.is_some()
        && destination.is_none_or(|record| record.version() != capture.selected_version);
    let full = destination.is_some_and(|record| record.items.len() + capture.items.len() > 64);
    let mut contents = body();
    if stale {
        contents = contents.child(label(s.tr(
            "目标集合已更新或删除，内容已保留，请重新选择集合并确认。",
            "The target collection changed or was deleted. Your text is preserved. Select a collection again."
        ), 12.0, 550.0, p.danger).w_full().padding(9.0).radius(8.0).fill(p.danger_soft).wrap());
    }
    if !s.collection.error.is_empty() {
        contents = contents.child(error(s, p));
    }
    if capture.loading {
        contents = contents.child(label(
            s.tr("正在读取文本…", "Loading text…"),
            13.0,
            500.0,
            p.muted,
        ));
    } else if let Some(entry) = capture.items.first() {
        contents = contents
            .child(label(
                s.tr("待添加内容", "Content to Add"),
                12.0,
                650.0,
                p.muted,
            ))
            .child(
                label(&entry.value, 13.0, 400.0, p.text)
                    .max_lines(5)
                    .wrap()
                    .w_full()
                    .padding(9.0)
                    .fill(p.soft)
                    .radius(8.0),
            )
            .child(label(s.tr("内容项名称", "Item Name"), 12.0, 650.0, p.text))
            .child(
                field(
                    s,
                    p,
                    "collection-capture-item",
                    &entry.label,
                    s.tr("内容项名称", "Item Name"),
                    |s, value| {
                        if let Some(entry) = s
                            .collection
                            .capture
                            .as_mut()
                            .and_then(|capture| capture.items.first_mut())
                        {
                            entry.label = value;
                        }
                    },
                )
                .h(34.0)
                .px(7.0)
                .border(1.0, p.border)
                .radius(7.0),
            )
            .child(label(s.tr("保存到", "Save To"), 13.0, 650.0, p.text))
            .child(
                field(
                    s,
                    p,
                    "collection-capture-query",
                    &capture.query,
                    s.tr("搜索集合…", "Search collections…"),
                    |s, query| {
                        if let Some(capture) = &mut s.collection.capture {
                            capture.query = query;
                        }
                    },
                )
                .h(33.0)
                .px(7.0)
                .border(1.0, p.border)
                .radius(7.0),
            );
        let query = capture.query.trim().to_lowercase();
        let mut choices: Vec<_> = s
            .collection
            .records
            .iter()
            .filter(|record| !record.deleted && record.name.to_lowercase().contains(&query))
            .collect();
        choices.sort_by(|a, b| {
            b.favorite
                .cmp(&a.favorite)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        for record in choices {
            let id = record.id.clone();
            let caption = format!("{} · {}", record.name, record.items.len());
            let version = record.version();
            contents = contents.child(
                button(
                    p,
                    caption,
                    capture.selected.as_ref() == Some(&id),
                    record.items.len() + capture.items.len() <= 64,
                    move |s| {
                        if let Some(capture) = &mut s.collection.capture {
                            capture.selected = Some(id.clone());
                            capture.selected_version = version.clone();
                            s.collection.error.clear();
                        }
                    },
                )
                .w_full(),
            );
        }
        contents = contents.child(button(
            p,
            s.tr("新建集合", "New Collection"),
            false,
            !s.collection.busy,
            |s| {
                if let Some(capture) = &s.collection.capture {
                    s.edit_collection_draft(Draft {
                        items: capture.items.clone(),
                        ..Draft::default()
                    });
                }
            },
        ));
    } else {
        let ids = capture.ids.clone();
        let append = capture.append;
        contents = contents
            .child(label(
                s.tr("未读取到可用文本", "No available text found"),
                12.0,
                500.0,
                p.danger,
            ))
            .child(button(
                p,
                s.tr("重试", "Retry"),
                false,
                !s.collection.busy,
                move |s| {
                    s.collection.capture = None;
                    s.capture_collection(ids.clone(), append);
                },
            ));
    }
    shell(p)
        .child(top(s, p, s.tr("添加到集合", "Add to Collection")))
        .child(contents)
        .child(
            bottom(p)
                .justify_end()
                .child(button(
                    p,
                    s.tr("取消", "Cancel"),
                    false,
                    !s.collection.busy,
                    |s| {
                        s.collection_close_page();
                    },
                ))
                .child(button(
                    p,
                    s.tr("添加", "Add"),
                    true,
                    capture.selected.is_some()
                        && !stale
                        && !full
                        && !capture.loading
                        && !s.collection.busy
                        && !capture.items.is_empty(),
                    |s| s.collection_save(true),
                )),
        )
}

fn sync(s: &State, p: Palette) -> El {
    let status = &s.collection.sync_status;
    let mut content = body()
        .child(label(
            s.tr("集合同步", "Collection Sync"),
            17.0,
            650.0,
            p.text,
        ))
        .child(label(
            s.tr("跟随剪贴板同步设置", "Follows clipboard sync settings"),
            12.0,
            500.0,
            p.secondary,
        ))
        .child(
            label(
                if status["syncEnabled"].as_bool().unwrap_or(false) {
                    s.tr("集合同步已开启", "Collection sync is enabled")
                } else {
                    s.tr("集合同步已关闭", "Collection sync is disabled")
                },
                13.0,
                650.0,
                p.text,
            )
            .padding(9.0)
            .fill(p.soft)
            .radius(8.0),
        );
    if let Some(peers) = status["peers"].as_array() {
        for peer in peers {
            if let Some(name) = peer["deviceName"].as_str() {
                content = content.child(
                    row()
                        .w_full()
                        .min_h(37.0)
                        .center_y()
                        .gap(7.0)
                        .px(8.0)
                        .fill(p.soft)
                        .radius(8.0)
                        .child(icon("device", 16.0, p.accent_strong))
                        .child(label(name, 13.0, 600.0, p.text).grow(1.0))
                        .child(label(
                            peer["status"].as_str().unwrap_or_default(),
                            11.0,
                            500.0,
                            p.muted,
                        )),
                );
            }
        }
    }
    if !s.collection.error.is_empty() {
        content = content.child(error(s, p));
    }
    content = content.child(button(
        p,
        s.tr("查看设置", "View Settings"),
        false,
        true,
        |s| s.collection_mutate(json!({"type": "openSettings"})),
    ));
    shell(p)
        .child(top(s, p, s.tr("集合同步", "Collection Sync")))
        .child(content)
        .child(bottom(p).justify_end().child(button(
            p,
            s.tr("重试同步", "Retry Sync"),
            true,
            !s.collection.busy,
            |s| s.collection_mutate(json!({"type": "retry"})),
        )))
}

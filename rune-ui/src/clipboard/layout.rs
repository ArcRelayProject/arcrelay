//! Index variable-height cards once per history snapshot or width change.
//! Scrolling only visits the mounted and prefetched ranges.
use super::{Filter, Item, State};
use std::collections::HashMap;
use std::ops::Range;

pub(super) const CARD_GAP: f32 = 8.0;
pub(super) const CARD_BORDER: f32 = 1.0;
pub(super) const META_HEIGHT: f32 = 26.0;
pub(super) const CARD_FRAME_HEIGHT: f32 = META_HEIGHT + 2.0 * CARD_BORDER;
pub(super) const SINGLE_LINE_HEIGHT: f32 = 40.0;

#[derive(Default)]
pub(super) struct Layout {
    rows: Vec<Row>,
    index: HashMap<u64, usize>,
    end: f32,
}

#[derive(Clone, Copy)]
struct Row {
    pin: bool,
    index: usize,
    top: f32,
}

impl Row {
    fn item(self, state: &State) -> &Item {
        if self.pin {
            &state.app_pins[self.index]
        } else {
            &state.items[self.index]
        }
    }
}

impl Layout {
    fn new(state: &State) -> Self {
        let pinned = state.filter == Filter::All && state.nearby.is_none();
        let mut rows = Vec::with_capacity(state.items.len() + state.app_pins.len());
        let mut index = HashMap::with_capacity(rows.capacity());
        let mut top = 8.;
        for (pin, items) in [(true, &state.app_pins), (false, &state.items)] {
            if pin && !pinned {
                continue;
            }
            for (i, item) in items.iter().enumerate() {
                if let std::collections::hash_map::Entry::Vacant(slot) = index.entry(item.id) {
                    slot.insert(rows.len());
                    rows.push(Row { pin, index: i, top });
                    top += state.row_height(item);
                }
            }
        }
        Self {
            rows,
            index,
            end: top,
        }
    }

    pub(super) fn len(&self) -> usize {
        self.rows.len()
    }
    pub(super) fn top(&self, index: usize) -> f32 {
        self.rows.get(index).map_or(self.end, |row| row.top)
    }
    pub(super) fn index(&self, id: u64) -> Option<usize> {
        self.index.get(&id).copied()
    }
    pub(super) fn item<'a>(&self, state: &'a State, index: usize) -> &'a Item {
        self.rows[index].item(state)
    }

    pub(super) fn first_at(&self, top: f32) -> usize {
        self.rows
            .partition_point(|row| row.top <= top)
            .saturating_sub(1)
    }

    fn intersecting(&self, top: f32, bottom: f32) -> Range<usize> {
        let start = self.first_at(top);
        let end = self.rows.partition_point(|row| row.top < bottom);
        start.min(end)..end
    }

    pub(super) fn mounted(&self, scroll: f32, height: f32) -> Range<usize> {
        self.intersecting(scroll - height * 0.5, scroll + height * 1.5)
    }

    // Number a partially clipped card only once at least half of it is visible.
    pub(super) fn quick(&self, scroll: f32, height: f32) -> Range<usize> {
        let bottom = scroll + height;
        let mut range = self.intersecting(scroll, bottom);
        let visible = |i| {
            let top = self.top(i);
            let end = self.top(i + 1) - CARD_GAP;
            end.min(bottom) - top.max(scroll) >= (end - top).min(height) * 0.5
        };
        while !range.is_empty() && !visible(range.start) {
            range.start += 1;
        }
        while !range.is_empty() && !visible(range.end - 1) {
            range.end -= 1;
        }
        range.end = range.end.min(range.start + 9);
        range
    }

    pub(super) fn buffered(&self, scroll: f32, height: f32) -> Range<usize> {
        self.intersecting(scroll - height * 0.5, scroll + height * 1.75)
    }

    pub(super) fn retained(&self, scroll: f32, height: f32) -> Range<usize> {
        self.intersecting(scroll - height * 4., scroll + height * 5.)
    }
}

impl State {
    pub(super) fn layout(&self) -> &Layout {
        self.layout.get_or_init(|| Layout::new(self))
    }
}

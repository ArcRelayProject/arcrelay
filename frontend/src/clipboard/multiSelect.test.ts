import assert from "node:assert/strict";
import test from "node:test";

import { appendSelectedIds, selectionOrders, toggleSelectedId } from "./multiSelect.ts";

test("preserves the order in which clipboard items are selected", () => {
  let selected: number[] = [];
  selected = toggleSelectedId(selected, 7);
  selected = toggleSelectedId(selected, 3);
  selected = toggleSelectedId(selected, 9);
  assert.deepEqual(selected, [7, 3, 9]);
  assert.equal(selectionOrders(selected).get(3), 2);
});

test("removes a deselected item and closes the order gap", () => {
  const selected = toggleSelectedId([7, 3, 9], 3);
  assert.deepEqual(selected, [7, 9]);
  assert.equal(selectionOrders(selected).get(9), 2);
});

test("appends bulk selection without duplicates", () => {
  assert.deepEqual(appendSelectedIds([3, 7], [7, 9, 3, 11]), [3, 7, 9, 11]);
});

test("bulk selection retains existing ranks and ignores repeated page entries", () => {
  const existing = [4, 0];
  const orders = selectionOrders(appendSelectedIds(existing, [0, 3, 3, 4, 1]));
  assert.deepEqual(
    [...orders],
    [
      [4, 1],
      [0, 2],
      [3, 3],
      [1, 4],
    ],
  );
  assert.equal(orders.has(7), false);
  assert.deepEqual(existing, [4, 0]);
});

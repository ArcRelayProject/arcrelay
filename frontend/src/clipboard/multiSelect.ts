export function toggleSelectedId(selectedIds: number[], id: number) {
  return selectedIds.includes(id)
    ? selectedIds.filter((selectedId) => selectedId !== id)
    : [...selectedIds, id];
}

export function appendSelectedIds(selectedIds: number[], ids: number[]) {
  return Array.from(new Set([...selectedIds, ...ids]));
}

export function selectionOrders(selectedIds: readonly number[]) {
  const orders = new Map<number, number>();
  selectedIds.forEach((id, index) => orders.set(id, index + 1));
  return orders;
}

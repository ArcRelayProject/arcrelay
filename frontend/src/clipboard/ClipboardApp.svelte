<script lang="ts">
  import { dismissibleDropdown } from "../dismissibleDropdown";
  import { t } from "../localization";
  import { translate as uiTranslate, language as uiLanguage, setLanguage } from "../i18n";
  import { SubscriptionScope } from "../subscriptions";
  import { observeWindowVisibility } from "./windowVisibility";
  import { onMount, onDestroy, tick } from "svelte";
  import { Dialog } from "bits-ui";
  import {
    Check,
    ArrowLeft,
    CaretDown,
    ClipboardText,
    ClockCounterClockwise,
    FileText,
    FolderPlus,
    ImageSquare,
    ListNumbers,
    LockKey,
    MagnifyingGlass,
    PushPin,
    StackSimple,
    Star,
    Tag,
    TextT,
    Trash,
    X,
  } from "phosphor-svelte";

  import CollectionPanel from "../features/collections/CollectionPanel.svelte";
  import CollectionCapture from "../features/collections/CollectionCapture.svelte";
  import type { ClipboardCollection } from "../ipc/generated";
  let collectionEditing = false;
  let collectionFocus = "";
  let captureIds: number[] = [];
  let captureIntent: "add" | "new" = "new";
  let captureScrollTop = 0;
  let collectionToast = "";
  let collectionToastTimer: ReturnType<typeof setTimeout>;
  function notifyCollection(message: string) {
    clearTimeout(collectionToastTimer);
    collectionToast = message;
    collectionToastTimer = setTimeout(() => (collectionToast = ""), 3500);
  }
  function collectHistory(ids: number[], intent: "add" | "new" = "new") {
    if (captureIds.length) return;
    captureScrollTop = scrollElement?.scrollTop ?? scrollTop;
    captureIntent = intent;
    captureIds = [...ids];
    loadGeneration += 1;
    loading = false;
  }
  async function closeCollectionCapture() {
    captureIds = [];
    await tick();
    if (scrollElement) scrollElement.scrollTop = captureScrollTop;
    scrollTop = captureScrollTop;
    updateVisibleRange();
  }
  function collectionCaptured(record: ClipboardCollection, appended: boolean) {
    if (appended) {
      void closeCollectionCapture();
      notifyCollection("已添加到 " + record.name);
    } else {
      captureIds = [];
      selectedIds = [];
      collectionFocus = record.id;
      abandonNearby();
      setSearchState("", "collections", null);
      notifyCollection("已保存为集合 · " + record.items.length + " 项");
    }
  }
  onDestroy(() => clearTimeout(collectionToastTimer));
  import BrandLogo from "../BrandLogo.svelte";
  import type { AppSettings, ClipboardSortPreference, LanguagePreference } from "../types";
  import ClipboardLabelDialog from "./ClipboardLabelDialog.svelte";
  import ClipboardRow from "./ClipboardRow.svelte";
  import ContentPreview from "./ContentPreview.svelte";
  import TextPreview from "./TextPreview.svelte";
  import {
    clipboardDragIds,
    createClipboardDragSession,
    type ClipboardDragMode,
    type ClipboardDragPhase,
  } from "./dragSession";
  import { clipboardBridge } from "./bridge";
  import { visibleQuickPasteIds } from "./quickPaste";
  import { HeightIndex } from "./heightIndex";
  import { filterClipboardLabels } from "./labelFilters";
  import { clearThumbnailCache } from "./thumbnailCache";
  import { clearHtmlPreviewCache } from "./htmlPreviewCache";
  import { clearFilePreviewCache } from "./filePreviewCache";
  import { loadAppSettings, localeFor, onAppSettingsChanged, tr } from "./i18n";
  import {
    isClipboardCompositionEvent,
    resolveClipboardKeyboardAction,
    resolvePreviewKeyboardAction,
    type ClipboardKeyboardMode,
  } from "./keyboardShortcuts";
  import { appendSelectedIds, selectionOrders, toggleSelectedId } from "./multiSelect";
  import { showClipboardContextMenu } from "./clipboardContextMenu";
  import { mergeAppPinnedEntries } from "./appPins";
  import InlineContextMenu from "./InlineContextMenu.svelte";
  import {
    inlineContextMenu,
    closeInlineContextMenu,
    handleInlineMenuKey,
  } from "./inlineContextMenu";
  import { autoFocusSearch, installEditableFocus, isWindowsClipboard } from "./focusPolicy";
  import {
    historyQueryKey,
    mergeTimelineEntries,
    type NearbyHistory,
    type ScrollAnchor,
    type SearchSnapshot,
  } from "./historyNavigation";
  import type {
    ClipboardCursor,
    ClipboardFilter,
    ClipboardHistory,
    ClipboardItem,
    ClipboardKind,
    ClipboardLabel,
    ClipboardPasteMode,
  } from "./types";
  import type { NearbyClipboardPeer } from "./types";

  const FETCH_SIZE = 60;
  const VIRTUAL_OVERSCAN_VIEWPORTS = 1.5;
  const ROW_GAP = 8;
  const isMacPlatform = /Mac|iPhone|iPad/.test(navigator.platform);
  const windowsClipboard =
    isWindowsClipboard(navigator.platform, "__TAURI_INTERNALS__" in window) ||
    (import.meta.env.DEV &&
      new URLSearchParams(window.location.search).get("preview-platform") === "windows");
  let focusController: ReturnType<typeof installEditableFocus> | undefined;
  let navigationGeneration = 0;
  let focusRequest = 0;
  const primaryShortcutLabel = isMacPlatform ? "⌘" : "Ctrl+";
  const filters: Array<{
    id: ClipboardFilter;
    label: string;
    icon: typeof ClockCounterClockwise;
    size: number;
    weight?: "fill";
  }> = [
    { id: "all", label: "最近", icon: ClockCounterClockwise, size: 19 },
    { id: "text", label: "文本", icon: TextT, size: 20 },
    { id: "image", label: "图片", icon: ImageSquare, size: 20 },
    { id: "files", label: "文件", icon: FileText, size: 19 },
    { id: "collections", label: "集合", icon: StackSimple, size: 20 },
    { id: "favorites", label: "收藏", icon: Star, size: 20, weight: "fill" },
  ];

  $: language = $uiLanguage;
  let sortBy: ClipboardSortPreference = "updatedAt";
  let filter: ClipboardFilter = "all";
  let search = "";
  let debouncedSearch = "";
  let history: ClipboardHistory = { revision: 0, entries: [], nextCursor: null, totalCount: 0 };
  let selectedId: number | null = null;
  let selectedIds: number[] = [];
  let multiPasting = false;
  let selectedItems: ClipboardItem[] = [];
  let combinedPasteAvailable = false;
  let windowVisible = !("__TAURI_INTERNALS__" in window);
  let targetApplication: import("../ipc/generated").ClipboardTargetApplication | null = null;
  let applicationPinIds = new Set<number>();
  let applicationPins: ClipboardItem[] = [];
  let openingContextMenu = false;
  let contextMenuGeneration = 0;
  let checkingApplication = false;
  let loading = true;
  let loadingMore = false;
  let ocrPasting = false;
  let pasteInFlight = false;
  let pasteError = "";
  let dragPhase: ClipboardDragPhase = "idle";
  let dragCount = 0;
  let dragError = "";
  $: dragBusy = dragPhase !== "idle";
  const dragSession = createClipboardDragSession({
    prepare: (request) => clipboardBridge.prepareDrag(request),
    start: (token) => clipboardBridge.startDrag(token),
    cancel: (token) => clipboardBridge.cancelDrag(token),
    state: (phase, count) => {
      const wasBusy = dragPhase !== "idle";
      dragPhase = phase;
      dragCount = count;
      if (phase === "idle" && wasBusy && windowVisible && historyRefreshPending)
        requestHistoryRefresh();
    },
    error: (reason) => {
      dragError = reason === "Drag failed" ? uiTranslate("拖放失败", $uiLanguage) : String(reason);
    },
  });
  let historyRefreshPending = false;
  let interactionUntil = 0;
  let historyRefreshTimer: number | undefined;
  let error = "";
  let labelFilterOpen = false;
  let labelFilterPinned = false;
  let labelFilterCloseTimer: number | undefined;
  let labelSearch = "";
  let activeLabelOptionIndex = 0;
  let labelSearchInput: HTMLInputElement;
  let moreLabelsButton: HTMLButtonElement;
  let keyboardMode: ClipboardKeyboardMode = "search";
  let previewDialogOpen = false;
  let previewingItem: ClipboardItem | null = null;
  let previewGeneration = 0;
  let previewModel: import("../ipc/generated").ClipboardTextPreview | null = null;
  let previewLoading = false;
  let previewError = "";
  let previewActionBusy = false;
  let imagePreviewReady = false;
  let editDialogOpen = false;
  let editingItem: ClipboardItem | null = null;
  let editOrigins = new Map<number, number>();
  let originsGeneration = 0;
  $: void refreshEditOrigins(history.entries);
  async function refreshEditOrigins(entries: ClipboardItem[]) {
    const generation = ++originsGeneration;
    try {
      const origins = await clipboardBridge.editOrigins(
        entries.slice(0, 500).map((item) => item.id),
      );
      if (generation === originsGeneration) editOrigins = new Map(origins);
    } catch {
      if (generation === originsGeneration) editOrigins = new Map();
    }
  }
  async function viewOriginal(sourceId: number) {
    const page = await clipboardBridge.timeline({ type: "around", id: sourceId }, sortBy);
    const original = page?.entries.find((item) => item.id === sourceId);
    if (original) await viewNearby(original);
    else error = "原记录已被删除或清理。";
  }
  let labelDialogOpen = false;
  let managingLabels = false;
  let labelingItem: ClipboardItem | null = null;
  let labels: ClipboardLabel[] = [];
  let selectedLabelIds: string[] = [];
  let newLabelName = "";
  let newLabelColor = "#5B5FF0";
  let newLabelInput: HTMLInputElement;
  let selectedLabelFilter: string | null = null;
  let nearbyPeers: NearbyClipboardPeer[] = [];
  let windowPinned = false;
  let scrollElement: HTMLElement;
  let scrollTop = 0;
  let viewportHeight = 0;
  let visibleStartIndex = 0;
  let visibleEndIndex = 0;
  let virtualStartIndex = 0;
  let virtualEndIndex = 0;
  let virtualTopPadding = 0;
  let virtualBottomPadding = 0;
  let renderedEntries: Array<{ item: ClipboardItem; index: number }> = [];
  let rowHeights = new Map<number, number>();
  let heightIndex = new HeightIndex([]);
  let indexedEntries: ClipboardItem[] | undefined;
  let indexedMeasurements: Map<number, number> | undefined;
  let scrollResizeObserver: ResizeObserver | undefined;
  let searchInput: HTMLInputElement;
  let debounceTimer: number | undefined;
  let scrollAnimationFrame = 0;
  let loadGeneration = 0;
  let loadedQueryKey: string | null = null;
  let nearby: NearbyHistory | null = null;
  let locating = false;
  let navigationError = "";
  let positionAnchor: ScrollAnchor | null = null;
  let historyChangeCount = 0;
  let appearanceMedia: MediaQueryList | undefined;
  let handleSystemThemeChange: (() => void) | undefined;

  $: entryIndex = ensureHeightIndex(history.entries);
  $: selectedOrders = selectionOrders(selectedIds);
  $: selectedItems = selectedIds
    .map((id) => history.entries[entryIndex.indexOf(id)])
    .filter((item): item is ClipboardItem => Boolean(item));
  $: combinedPasteAvailable =
    selectedItems.length === selectedIds.length &&
    selectedItems.every((item) => item.available && (item.kind === "text" || item.kind === "html"));
  $: multiPasteAvailable =
    selectedItems.length === selectedIds.length &&
    selectedItems.every(
      (item) =>
        item.available && (item.kind === "text" || item.kind === "html" || item.kind === "image"),
    );
  let currentSettings: AppSettings | undefined;

  $: imagePreviewReady =
    previewingItem?.kind === "image" &&
    !previewingItem.sensitive &&
    !previewLoading &&
    !previewError;

  $: selectedIndex = entryIndex.indexOf(selectedId);
  $: selectedItem = selectedIndex >= 0 ? history.entries[selectedIndex] : null;
  let quickPasteIds: number[] = [];
  $: shortcutNumbers = new Map(quickPasteIds.map((id, index) => [id, index + 1]));
  $: rowShortcutModifier = primaryShortcutLabel;
  $: selectedLabel = labels.find((label) => label.id === selectedLabelFilter) ?? null;
  $: filteredLabels = filterClipboardLabels(labels, labelSearch);
  $: showAllLabelOption = !labelSearch.trim();
  $: if (!dragBusy) recalculateVisibleRange(history.entries, scrollTop, viewportHeight);
  $: {
    window.clearTimeout(debounceTimer);
    const value = search;
    debounceTimer = window.setTimeout(() => {
      debouncedSearch = value;
      reloadForQuery(filter, value, selectedLabelFilter);
    }, 180);
  }
  $: reloadForQuery(filter, debouncedSearch, selectedLabelFilter);

  function reloadForQuery(nextFilter: ClipboardFilter, query: string, labelId: string | null) {
    const key = historyQueryKey(query, nextFilter, labelId);
    if (key === loadedQueryKey) return;
    loadedQueryKey = key;
    nearby = null;
    positionAnchor = null;
    navigationError = "";
    void load();
  }

  function setSearchState(query: string, nextFilter: ClipboardFilter, labelId: string | null) {
    window.clearTimeout(debounceTimer);
    loadedQueryKey = historyQueryKey(query, nextFilter, labelId);
    search = query;
    debouncedSearch = query;
    filter = nextFilter;
    selectedLabelFilter = labelId;
    closeLabelFilter();
  }

  function abandonNearby() {
    loadGeneration += 1;
    nearby = null;
    locating = false;
    loading = false;
    loadingMore = false;
    positionAnchor = null;
    navigationError = "";
  }

  function handleSearchInput(event: Event) {
    search = (event.currentTarget as HTMLInputElement).value;
    abandonNearby();
    loadedQueryKey = null;
  }

  function changeFilter(value: ClipboardFilter) {
    abandonNearby();
    filter = value;
    if (value === "collections") selectedLabelFilter = null;
    loadedQueryKey = null;
    reloadForQuery(filter, debouncedSearch, selectedLabelFilter);
  }

  function estimatedRowHeight(item: ClipboardItem) {
    if (item.kind === "image") return 140;
    if (item.kind === "files") return item.itemCount > 2 ? 164 : item.itemCount > 1 ? 141 : 112;
    if (item.kind === "html") return 126;
    if (
      item.kind === "text" &&
      (item.preview.includes("\n") || /^(git|npm|pnpm|yarn|cargo|cd)\s/m.test(item.preview.trim()))
    )
      return 108;
    return 94;
  }

  function rowBlockHeight(item: ClipboardItem) {
    return (rowHeights.get(item.id) ?? estimatedRowHeight(item)) + ROW_GAP;
  }

  function ensureHeightIndex(entries = history.entries) {
    if (indexedEntries !== entries || indexedMeasurements !== rowHeights) {
      heightIndex = new HeightIndex(
        entries.map((item) => ({ id: item.id, height: rowBlockHeight(item) })),
      );
      indexedEntries = entries;
      indexedMeasurements = rowHeights;
    }
    return heightIndex;
  }

  function offsetForIndex(index: number) {
    return ensureHeightIndex().offset(index);
  }
  function anchorTop(anchor: ScrollAnchor) {
    return ensureHeightIndex().anchorTop(anchor);
  }

  function recalculateVisibleRange(entries: ClipboardItem[], top: number, height: number) {
    if (dragBusy) return;
    if (entries.length === 0) {
      quickPasteIds = [];
      visibleStartIndex = 0;
      visibleEndIndex = 0;
      virtualStartIndex = 0;
      virtualEndIndex = 0;
      virtualTopPadding = 0;
      virtualBottomPadding = 0;
      renderedEntries = [];
      return;
    }

    const index = ensureHeightIndex(entries);
    const viewportBottom = top + Math.max(height, 1);
    const first = Math.min(index.indexAt(Math.max(0, top)), entries.length - 1);
    const end = index.indexAt(viewportBottom);
    const last = Math.min(entries.length, end + (index.offset(end) < viewportBottom ? 1 : 0));

    quickPasteIds = visibleQuickPasteIds(
      entries,
      first,
      last,
      top,
      height,
      (i) => index.offset(i),
      ROW_GAP,
    );
    visibleStartIndex = first;
    visibleEndIndex = last;
    const overscan = Math.max(height * VIRTUAL_OVERSCAN_VIEWPORTS, 600);
    virtualStartIndex = index.indexAt(Math.max(0, top - overscan));
    virtualEndIndex = Math.min(entries.length, index.indexAt(viewportBottom + overscan) + 1);
    virtualTopPadding = offsetForIndex(virtualStartIndex);
    virtualBottomPadding = Math.max(0, index.total - index.offset(virtualEndIndex));
    renderedEntries = entries
      .slice(virtualStartIndex, virtualEndIndex)
      .map((item, itemOffset) => ({ item, index: virtualStartIndex + itemOffset }));
  }

  function updateVisibleRange() {
    recalculateVisibleRange(history.entries, scrollTop, viewportHeight);
  }

  function measureClipboardItem(node: HTMLElement) {
    const update = () => {
      const id = Number(node.dataset.clipboardId);
      const height = node.getBoundingClientRect().height;
      if (!Number.isFinite(id) || height <= 0 || Math.abs((rowHeights.get(id) ?? 0) - height) < 0.5)
        return;
      if (nearby && !positionAnchor) positionAnchor = viewportAnchor();
      ensureHeightIndex().set(id, height + ROW_GAP);
      rowHeights.set(id, height);
      scheduleListMetricsUpdate();
    };
    const observer = new ResizeObserver(update);
    observer.observe(node);
    requestAnimationFrame(update);
    return { destroy: () => observer.disconnect() };
  }

  function scheduleListMetricsUpdate() {
    if (scrollAnimationFrame) return;
    scrollAnimationFrame = requestAnimationFrame(() => {
      scrollAnimationFrame = 0;
      if (positionAnchor && scrollElement) {
        const top = anchorTop(positionAnchor);
        if (top !== null) scrollElement.scrollTop = top;
      }
      scrollTop = scrollElement?.scrollTop ?? 0;
      viewportHeight = scrollElement?.clientHeight ?? viewportHeight;
      updateVisibleRange();
      void maybeLoadMore();
    });
  }

  function observeListContent(node: HTMLElement) {
    const update = () => scheduleListMetricsUpdate();
    const observer = new ResizeObserver(update);
    observer.observe(node);
    requestAnimationFrame(update);
    return { destroy: () => observer.disconnect() };
  }

  onMount(() => {
    let disposed = false;
    const scope = new SubscriptionScope();
    if (windowsClipboard) {
      focusController = installEditableFocus({
        editing: async (editing) => {
          navigationGeneration = await clipboardBridge.setEditing(editing);
        },
        activate: async () => {
          navigationGeneration = await clipboardBridge.activateNavigation();
        },
        visible: () => windowVisible && !disposed,
        error: (reason) => {
          if (!disposed) error = String(reason);
        },
      });
    }

    void (async () => {
      // Attach history listeners before visibility queries and other initialization.
      await scope.add(
        clipboardBridge.onChanged(() => {
          historyChangeCount += 1;
          requestHistoryRefresh();
        }),
      );
      await scope.add(
        clipboardBridge.onOcrChanged(() => {
          if (debouncedSearch.trim()) requestHistoryRefresh();
        }),
      );
      await scope.add(clipboardBridge.onDragEnded((event) => dragSession.ended(event)));
      if (windowsClipboard) {
        await scope.add(
          clipboardBridge.onNavigation((key) => {
            if (!windowVisible || key.generation !== navigationGeneration) return;
            handleKeyDown(new KeyboardEvent("keydown", { ...key, cancelable: true }));
          }),
        );
        await scope.add(
          clipboardBridge.onNavigationPaused(() => {
            navigationGeneration = 0;
            focusRequest++;
            focusController?.pause();
            contextMenuGeneration++;
            openingContextMenu = false;
            closeInlineContextMenu();
            keyboardMode = "results";
          }),
        );
      }
      // A newly created WebView may become visible before JS attaches.
      await scope.add(
        observeWindowVisibility(
          clipboardBridge,
          () => {
            windowVisible = true;
            // Every wake starts at the default page, without a saved query or anchor.
            abandonNearby();
            setSearchState("", "all", null);
            selectedId = null;
            selectedIds = [];
            scrollTop = 0;
            scrollElement?.scrollTo({ top: 0 });
            pasteError = "";
            window.clearTimeout(historyRefreshTimer);
            historyRefreshPending = false;
            const shouldFocusSearch = autoFocusSearch(
              windowsClipboard,
              currentSettings?.clipboardAutoFocusSearch,
            );
            resetRestoredFocus();
            keyboardMode = shouldFocusSearch ? "search" : "results";
            void load().then(async () => {
              if (disposed || !windowVisible) return;
              if (windowsClipboard)
                navigationGeneration = await clipboardBridge.navigationReady(true);
              requestAnimationFrame(() => {
                scheduleListMetricsUpdate();
                if (shouldFocusSearch) void focusSearch().catch(console.error);
                else focusSelectedRow();
              });
            });
          },
          () => {
            windowVisible = false;
            contextMenuGeneration++;
            openingContextMenu = false;
            targetApplication = null;
            applicationPins = [];
            applicationPinIds = new Set();
            dragSession.cancel();
            focusRequest++;
            focusController?.pause();
            closeInlineContextMenu();
            if (windowsClipboard) void clipboardBridge.navigationReady(false).catch(() => {});
            window.clearTimeout(historyRefreshTimer);
            historyRefreshPending = false;
            loadGeneration += 1;
            loading = false;
            loadingMore = false;
            locating = false;
            nearby = null;
            navigationError = "";
            positionAnchor = null;
            loadedQueryKey = null;
            window.clearTimeout(debounceTimer);
            clearThumbnailCache();
            resetRestoredFocus();
            clearHtmlPreviewCache();
            clearFilePreviewCache();
            keyboardMode = "search";
            closeLabelFilter();
            selectedLabelFilter = null;
            previewGeneration++;
            previewDialogOpen = false;
            previewingItem = null;
            previewModel = null;
            previewError = "";
            previewActionBusy = false;
            search = "";
            selectedId = null;
            selectedIds = [];
            scrollElement?.scrollTo({ top: 0 });
            scrollTop = 0;
            history = { revision: 0, entries: [], nextCursor: null, totalCount: 0 };
            rowHeights = new Map();
          },
        ),
      );

      const settings = await loadAppSettings();
      if (!disposed) {
        const sortChanged = settings.clipboardSortBy !== sortBy;
        applySettings(settings);
        requestAnimationFrame(() => {
          if (autoFocusSearch(windowsClipboard, settings.clipboardAutoFocusSearch))
            void focusSearch();
          else focusSelectedRow();
        });
        appearanceMedia = window.matchMedia("(prefers-color-scheme: dark)");
        handleSystemThemeChange = () =>
          currentSettings?.theme === "system" && applyTheme(currentSettings);
        appearanceMedia.addEventListener("change", handleSystemThemeChange);
        if (sortChanged && !nearby) void load();
      }
      await scope.add(
        onAppSettingsChanged((next) => {
          const sortChanged = next.clipboardSortBy !== sortBy;
          applySettings(next);
          if (sortChanged && !nearby) void load();
        }),
      );
      windowPinned = await clipboardBridge.pinned();
      nearbyPeers = await clipboardBridge.nearbyPeers().catch(() => []);
      labels = await clipboardBridge.labels().catch(() => []);
      const previewParams = new URLSearchParams(window.location.search);
      if (import.meta.env.DEV && previewParams.get("preview-theme") === "dark") {
        applyTheme({ theme: "dark" });
      }
      if (import.meta.env.DEV && previewParams.has("preview-multi-select")) {
        await load();
        selectedIds = history.entries
          .filter((item) => item.available && (item.kind === "text" || item.kind === "html"))
          .slice(0, 3)
          .map((item) => item.id);
        selectedId = null;
      }
      if (import.meta.env.DEV && previewParams.get("preview-dialog") === "labels") {
        await load();
        const previewItem =
          history.entries.find((item) => item.labels.length > 0) ?? history.entries[0];
        if (previewItem) await beginLabels(previewItem);
      }
      if (import.meta.env.DEV && previewParams.has("preview-nearby")) {
        setSearchState("ChatGPT", "all", null);
        await load();
        const previewItem = history.entries.find((item) => item.sourceApp === "ChatGPT");
        if (previewItem) await viewNearby(previewItem);
      }
      await scope.add(clipboardBridge.onPinChanged((value) => (windowPinned = value)));
      await scope.add(
        clipboardBridge.onContinuousPasteError((reason) => {
          error = reason;
        }),
      );
    })().catch((reason) => {
      if (!disposed) error = String(reason);
    });

    window.addEventListener("keydown", handlePreviewKeyDown, true);
    window.addEventListener("keydown", handleKeyDown);
    const dragMove = (event: PointerEvent) => dragSession.move(event);
    const dragRelease = (event: PointerEvent) => dragSession.release(event.pointerId);
    window.addEventListener("pointermove", dragMove, true);
    window.addEventListener("pointerup", dragRelease, true);
    window.addEventListener("pointercancel", dragRelease, true);
    scrollResizeObserver = new ResizeObserver(() => scheduleListMetricsUpdate());
    if (scrollElement) scrollResizeObserver.observe(scrollElement);
    viewportHeight = scrollElement?.clientHeight ?? 0;
    const applicationTimer = window.setInterval(() => void checkTargetApplication(), 750);
    return () => {
      window.clearInterval(applicationTimer);
      disposed = true;
      windowVisible = false;
      contextMenuGeneration++;
      dragSession.destroy();
      focusController?.destroy();
      closeInlineContextMenu();
      if (windowsClipboard) void clipboardBridge.navigationReady(false).catch(() => {});
      window.clearTimeout(debounceTimer);
      window.clearTimeout(historyRefreshTimer);
      window.clearTimeout(labelFilterCloseTimer);
      cancelAnimationFrame(scrollAnimationFrame);
      window.removeEventListener("keydown", handlePreviewKeyDown, true);
      window.removeEventListener("keydown", handleKeyDown);
      window.removeEventListener("pointermove", dragMove, true);
      window.removeEventListener("pointerup", dragRelease, true);
      window.removeEventListener("pointercancel", dragRelease, true);
      scrollResizeObserver?.disconnect();
      if (appearanceMedia && handleSystemThemeChange)
        appearanceMedia.removeEventListener("change", handleSystemThemeChange);
      scope.dispose();
    };
  });

  $: document.title = tr("ArcRelay 剪贴板", language);

  function applyLanguage(value: LanguagePreference) {
    setLanguage(value);
  }

  function applyTheme(settings: Pick<AppSettings, "theme">) {
    const resolvedTheme =
      settings.theme === "system"
        ? window.matchMedia("(prefers-color-scheme: dark)").matches
          ? "dark"
          : "light"
        : settings.theme;
    document.documentElement.dataset.theme = resolvedTheme;
    document.documentElement.style.colorScheme = resolvedTheme;
    const themeColor = resolvedTheme === "dark" ? "#1c1e24" : "#ffffff";
    document
      .querySelector<HTMLMetaElement>('meta[name="theme-color"]')
      ?.setAttribute("content", themeColor);
  }

  function applySettings(settings: AppSettings) {
    if (currentSettings && settings.revision < currentSettings.revision) return;
    currentSettings = settings;
    sortBy = settings.clipboardSortBy;
    applyLanguage(settings.language);
    applyTheme(settings);
  }

  function itemTimestamp(item: ClipboardItem) {
    return (nearby?.sortBy ?? sortBy) === "createdAt" ? item.firstCapturedAtMs : item.updatedAtMs;
  }

  function previewTimestamp(item: ClipboardItem) {
    return new Intl.DateTimeFormat(localeFor(language), {
      dateStyle: "medium",
      timeStyle: "short",
    }).format(itemTimestamp(item));
  }

  function timelineTimestamp(timestamp: number) {
    return new Intl.DateTimeFormat(localeFor(language), {
      dateStyle: "short",
      timeStyle: "short",
    }).format(timestamp);
  }

  function kindForFilter(value: ClipboardFilter): ClipboardKind | null {
    if (value === "text") return "text";
    if (value === "image") return "image";
    if (value === "files") return "files";
    return null;
  }

  function deferHistoryRefresh() {
    // A sync/last-used update must not move the row under the second click.
    interactionUntil = Date.now() + 700;
    if (historyRefreshPending) requestHistoryRefresh();
  }

  function requestHistoryRefresh() {
    historyRefreshPending = true;
    window.clearTimeout(historyRefreshTimer);
    if (
      !windowVisible ||
      locating ||
      pasteInFlight ||
      dragBusy ||
      openingContextMenu ||
      $inlineContextMenu
    )
      return;
    historyRefreshTimer = window.setTimeout(
      () => {
        if (
          !windowVisible ||
          locating ||
          pasteInFlight ||
          dragBusy ||
          openingContextMenu ||
          $inlineContextMenu
        )
          return;
        historyRefreshPending = false;
        void load({ preservePosition: true });
      },
      Math.max(0, interactionUntil - Date.now()),
    );
  }

  async function checkTargetApplication() {
    if (
      checkingApplication ||
      !windowVisible ||
      loading ||
      pasteInFlight ||
      dragBusy ||
      openingContextMenu ||
      $inlineContextMenu ||
      Date.now() < interactionUntil
    )
      return;
    if (captureIds.length) return;
    checkingApplication = true;
    const generation = loadGeneration;
    try {
      const target = await clipboardBridge.targetApplication();
      if (
        !windowVisible ||
        generation !== loadGeneration ||
        pasteInFlight ||
        dragBusy ||
        openingContextMenu ||
        $inlineContextMenu ||
        Date.now() < interactionUntil
      )
        return;
      if (target?.id !== targetApplication?.id) {
        targetApplication = target;
        applicationPins = [];
        applicationPinIds = new Set();
        if (!nearby && !locating) await load();
      }
    } catch (reason) {
      console.error(reason);
    } finally {
      checkingApplication = false;
    }
  }

  function finishPaste() {
    pasteInFlight = false;
    if (windowVisible && historyRefreshPending) requestHistoryRefresh();
  }

  async function load({
    append = false,
    cursor = null,
    preservePosition = false,
  }: { append?: boolean; cursor?: ClipboardCursor | null; preservePosition?: boolean } = {}) {
    if (!windowVisible) return;
    if (captureIds.length || dragBusy) {
      historyRefreshPending = true;
      return;
    }
    if (nearby) return refreshNearby();
    const generation = append ? loadGeneration : ++loadGeneration;
    if (!append) {
      loadedQueryKey = historyQueryKey(debouncedSearch, filter, selectedLabelFilter);
      locating = false;
      loadingMore = false;
    }
    append ? (loadingMore = true) : (loading = true);
    try {
      const target = append ? targetApplication : await clipboardBridge.targetApplication();
      const [firstPage, pins] = await Promise.all([
        clipboardBridge.history({
          search: debouncedSearch,
          kind: kindForFilter(filter),
          favoriteOnly: filter === "favorites",
          labelIds: selectedLabelFilter ? [selectedLabelFilter] : [],
          cursor,
          limit: FETCH_SIZE,
        }),
        append
          ? Promise.resolve(applicationPins)
          : target
            ? clipboardBridge.appPins(
                target.id,
                debouncedSearch,
                selectedLabelFilter ? [selectedLabelFilter] : [],
              )
            : Promise.resolve([]),
      ]);
      // Reload the loaded range so an automatic update also reaches paginated rows.
      let page = firstPage;
      const refreshedEntries = [...page.entries];
      const seen = new Set(refreshedEntries.map((item) => item.id));
      const refreshSize = preservePosition ? history.entries.length : FETCH_SIZE;
      while (!append && refreshedEntries.length < refreshSize && page.nextCursor) {
        if (generation !== loadGeneration) return;
        page = await clipboardBridge.history({
          search: debouncedSearch,
          kind: kindForFilter(filter),
          favoriteOnly: filter === "favorites",
          labelIds: selectedLabelFilter ? [selectedLabelFilter] : [],
          cursor: page.nextCursor,
          limit: FETCH_SIZE,
        });
        for (const item of page.entries) {
          if (!seen.has(item.id)) {
            seen.add(item.id);
            refreshedEntries.push(item);
          }
        }
        if (!page.entries.length) break;
      }
      const entries = mergeAppPinnedEntries(
        append ? [...history.entries, ...page.entries] : refreshedEntries,
        filter === "all" ? pins : [],
      );
      if (generation !== loadGeneration) return;
      if (
        dragBusy ||
        openingContextMenu ||
        $inlineContextMenu ||
        (preservePosition && (pasteInFlight || Date.now() < interactionUntil))
      ) {
        requestHistoryRefresh();
        return;
      }
      if (captureIds.length) return;
      const anchor = preservePosition && scrollTop > 0 ? viewportAnchor() : null;
      const previousSelection = selectedId;
      targetApplication = target;
      applicationPins = pins;
      applicationPinIds = new Set(pins.map((item) => item.id));
      history = {
        revision: page.revision,
        entries,
        nextCursor: page.nextCursor,
        totalCount: page.totalCount ?? history.totalCount,
      };
      if (!append) {
        rowHeights = new Map(
          entries.flatMap((item) => {
            const height = rowHeights.get(item.id);
            return height === undefined ? [] : [[item.id, height] as const];
          }),
        );
        const index = ensureHeightIndex(entries);
        selectedId =
          preservePosition && index.indexOf(previousSelection) >= 0
            ? previousSelection
            : (entries[0]?.id ?? null);
        selectedIds = selectedIds.filter((id) => index.indexOf(id) >= 0);
        if (preservePosition) {
          await restorePosition(anchor, scrollTop, generation);
        } else {
          scrollElement?.scrollTo({ top: 0 });
          scrollTop = 0;
        }
      }
      error = "";
    } catch (reason) {
      if (generation === loadGeneration)
        error = reason instanceof Error ? reason.message : String(reason);
    } finally {
      if (generation === loadGeneration) {
        if (append) loadingMore = false;
        loading = false;
      }
      requestAnimationFrame(() => {
        updateVisibleRange();
        void maybeLoadMore();
      });
    }
  }

  function viewportAnchor() {
    return ensureHeightIndex().anchor(scrollElement?.scrollTop ?? scrollTop);
  }

  async function restorePosition(
    anchor: ScrollAnchor | null,
    fallback: number,
    generation: number,
  ) {
    positionAnchor = anchor;
    scrollTop = (anchor && anchorTop(anchor)) ?? fallback;
    updateVisibleRange();
    await tick();
    if (generation !== loadGeneration) return;
    if (scrollElement) scrollElement.scrollTop = scrollTop;
    scheduleListMetricsUpdate();
  }

  function searchSnapshot(): SearchSnapshot {
    return {
      search: debouncedSearch,
      filter,
      labelId: selectedLabelFilter,
      sortBy,
      history,
      selectedId,
      selectedIds: [...selectedIds],
      scrollTop,
      scrollAnchor: viewportAnchor(),
      rowHeights: new Map(rowHeights),
      keyboardMode,
    };
  }

  async function viewNearby(item: ClipboardItem) {
    if (dragBusy) return;
    const snapshot = nearby?.snapshot ?? searchSnapshot();
    const timelineSort = nearby?.sortBy ?? sortBy;
    const generation = ++loadGeneration;
    const changeCount = historyChangeCount;
    locating = true;
    loading = false;
    loadingMore = false;
    navigationError = "";
    try {
      const page = await clipboardBridge.timeline({ type: "around", id: item.id }, timelineSort);
      if (generation !== loadGeneration || !windowVisible) return;
      if (dragBusy) {
        historyRefreshPending = true;
        return;
      }
      if (!page?.anchor) {
        navigationError = tr("这条记录已被删除或清理，无法查看附近记录。", language);
        return;
      }
      setSearchState("", "all", null);
      nearby = {
        snapshot,
        anchor: page.anchor,
        sortBy: timelineSort,
        newerCursor: page.newerCursor,
        olderCursor: page.olderCursor,
        updated: historyChangeCount !== changeCount,
      };
      history = {
        revision: page.revision,
        entries: page.entries,
        nextCursor: page.olderCursor,
        totalCount: page.totalCount,
      };
      selectedId = page.anchor.id;
      selectedIds = [];
      error = "";
      keyboardMode = "results";
      rowHeights = new Map();
      await tick();
      if (generation !== loadGeneration) return;
      viewportHeight = scrollElement?.clientHeight ?? viewportHeight;
      const target = page.entries.find((entry) => entry.id === page.anchor?.id)!;
      await restorePosition(
        { id: target.id, offset: (rowBlockHeight(target) - viewportHeight) / 2 },
        0,
        generation,
      );
      if (generation === loadGeneration) {
        await tick();
        if (!windowsClipboard) rowElement(target)?.focus({ preventScroll: true });
      }
    } catch (reason) {
      if (generation === loadGeneration) navigationError = String(reason);
    } finally {
      if (generation === loadGeneration) {
        locating = false;
        if (historyRefreshPending) requestHistoryRefresh();
      }
    }
  }

  async function returnToSearch() {
    if (!nearby) return;
    const snapshot = nearby.snapshot;
    abandonNearby();
    const generation = loadGeneration;
    setSearchState(snapshot.search, snapshot.filter, snapshot.labelId);
    history = snapshot.history;
    selectedId = snapshot.selectedId;
    selectedIds = [...snapshot.selectedIds];
    rowHeights = new Map(snapshot.rowHeights);
    keyboardMode = snapshot.keyboardMode;
    error = "";
    await restorePosition(snapshot.scrollAnchor, snapshot.scrollTop, generation);
    if (generation !== loadGeneration) return;
    if (snapshot.sortBy !== sortBy) {
      // The user may have changed global settings in another window. Never
      // render a saved old ordering with timestamps from a different ordering.
      positionAnchor = null;
      await load();
    }
    if (generation !== loadGeneration) return;
    requestHistoryRefresh();
    if (keyboardMode === "search") await focusSearch();
    else if (!windowsClipboard) {
      await tick();
      rowElement()?.focus({ preventScroll: true });
    }
  }

  async function refreshNearby() {
    if (dragBusy) {
      historyRefreshPending = true;
      return;
    }
    const context = nearby;
    if (!context || locating) return;
    const anchor = viewportAnchor();
    const generation = ++loadGeneration;
    const changeCount = historyChangeCount;
    loading = true;
    loadingMore = false;
    navigationError = "";
    try {
      const page = await clipboardBridge.timeline(
        { type: "around", id: anchor?.id ?? context.anchor.id },
        context.sortBy,
      );
      if (generation !== loadGeneration || !nearby) return;
      if (dragBusy) {
        historyRefreshPending = true;
        return;
      }
      if (!page) {
        await returnToSearch();
        return;
      }
      nearby = {
        ...context,
        newerCursor: page.newerCursor,
        olderCursor: page.olderCursor,
        updated: historyChangeCount !== changeCount,
      };
      history = {
        revision: page.revision,
        entries: page.entries,
        nextCursor: page.olderCursor,
        totalCount: page.totalCount,
      };
      const index = ensureHeightIndex(page.entries);
      selectedId = index.indexOf(selectedId) >= 0 ? selectedId : (page.anchor?.id ?? null);
      selectedIds = selectedIds.filter((id) => index.indexOf(id) >= 0);
      error = "";
      await restorePosition(anchor, scrollTop, generation);
    } catch (reason) {
      if (generation === loadGeneration) navigationError = String(reason);
    } finally {
      if (generation === loadGeneration) loading = false;
    }
  }

  async function loadTimelinePage(newer: boolean) {
    if (dragBusy) {
      historyRefreshPending = true;
      return;
    }
    const context = nearby;
    const cursor = newer ? context?.newerCursor : context?.olderCursor;
    if (!context || !cursor || loading || loadingMore || locating) return;
    const generation = loadGeneration;
    loadingMore = true;
    navigationError = "";
    try {
      const page = await clipboardBridge.timeline(
        { type: newer ? "newer" : "older", cursor },
        context.sortBy,
        FETCH_SIZE,
      );
      if (generation !== loadGeneration || !nearby) return;
      if (dragBusy) {
        historyRefreshPending = true;
        return;
      }
      if (!page) throw new Error(tr("没有找到剪贴板记录", language));
      const anchor = viewportAnchor();
      nearby = {
        ...nearby,
        newerCursor: newer ? page.newerCursor : nearby.newerCursor,
        olderCursor: newer ? nearby.olderCursor : page.olderCursor,
        updated: nearby.updated || page.revision !== history.revision,
      };
      history = {
        revision: page.revision,
        entries: mergeTimelineEntries(history.entries, page, newer),
        nextCursor: nearby.olderCursor,
        totalCount: page.totalCount ?? history.totalCount,
      };
      await restorePosition(anchor, scrollTop, generation);
    } catch (reason) {
      if (generation === loadGeneration) navigationError = String(reason);
    } finally {
      if (generation === loadGeneration) loadingMore = false;
    }
  }

  function releasePositionAnchor() {
    positionAnchor = null;
  }

  function selectIndex(index: number) {
    positionAnchor = null;
    const item = history.entries[index];
    if (!item) return;
    selectedId = item.id;
    const top = offsetForIndex(index);
    const bottom = top + rowBlockHeight(item);
    if (top < scrollTop) scrollElement?.scrollTo({ top });
    else if (bottom > scrollTop + viewportHeight) {
      scrollElement?.scrollTo({ top: Math.max(0, bottom - viewportHeight) });
    }
    requestAnimationFrame(() => {
      scrollElement
        ?.querySelector<HTMLElement>(`[data-clipboard-id="${item.id}"]`)
        ?.scrollIntoView({ block: "nearest" });
    });
  }

  function rowElement(item: ClipboardItem | null = selectedItem) {
    if (!item || !scrollElement) return null;
    return scrollElement.querySelector<HTMLElement>(
      `[data-clipboard-id="${item.id}"] .clipboard-row`,
    );
  }

  async function focusSearch({ select = false }: { select?: boolean } = {}) {
    const request = ++focusRequest;
    if (windowsClipboard && !(await focusController?.editing(true))) return;
    if (request !== focusRequest || !windowVisible) return;
    keyboardMode = "search";
    searchInput?.focus();
    if (select) searchInput?.select();
  }

  function resetRestoredFocus() {
    const activeElement = document.activeElement;
    if (activeElement instanceof HTMLElement) activeElement.blur();
  }

  function cancelSearch() {
    searchInput?.blur();
    if (windowsClipboard) void focusController?.editing(false);
    if (nearby) {
      abandonNearby();
      void load();
    }
    search = "";
    keyboardMode = "results";
    focusSelectedRow();
  }

  function focusSelectedRow() {
    const item = selectedItem ?? history.entries[0] ?? null;
    if (!item) return;
    selectedId = item.id;
    keyboardMode = "results";
    if (!windowsClipboard)
      requestAnimationFrame(() => rowElement(item)?.focus({ preventScroll: true }));
  }

  function focusRow(item: ClipboardItem) {
    selectedId = item.id;
    keyboardMode = "results";
  }

  function beginRecordDrag(
    event: PointerEvent,
    item: ClipboardItem,
    mode: ClipboardDragMode = "auto",
    includeSelection = true,
  ) {
    if (pasteInFlight || multiPasting || dragPhase === "dragging") return;
    const ids = includeSelection ? clipboardDragIds(item.id, selectedIds) : [item.id];
    dragError = "";
    // A normal selection click must not load payloads or probe file availability.
    // Resolve the immutable source only after the pointer crosses the drag threshold.
    dragSession.begin({ ids, mode }, event);
  }

  function beginSelectedTextDrag(
    event: PointerEvent,
    item: ClipboardItem,
    text: string,
    mode: ClipboardDragMode = "plain_text",
    nativeSelection = false,
  ) {
    if (!text || !item.available || pasteInFlight || dragPhase === "dragging") return;
    dragError = "";
    dragSession.begin(
      { ids: [item.id], mode, selection: { id: item.id, text } },
      event,
      nativeSelection,
    );
  }

  function selectRow(event: MouseEvent | undefined, item: ClipboardItem) {
    if (dragSession.suppressClick()) return;
    const toggleMulti = Boolean(event?.metaKey || event?.ctrlKey) || selectedIds.length > 0;
    if (!toggleMulti) {
      focusRow(item);
      return;
    }
    selectedIds = toggleSelectedId(selectedIds, item.id);
    selectedId = selectedIds.length > 0 ? null : item.id;
    keyboardMode = "results";
  }

  function clearMultiSelection() {
    const fallback =
      history.entries.find((item) => selectedOrders.has(item.id)) ?? history.entries[0] ?? null;
    selectedIds = [];
    selectedId = fallback?.id ?? null;
  }

  async function pasteSelectedItems() {
    if (selectedIds.length === 0 || multiPasting || pasteInFlight || dragBusy) return;
    if (!multiPasteAvailable) {
      error = uiTranslate("多选粘贴仅支持可用的文本和图片", $uiLanguage);
      return;
    }
    multiPasting = true;
    pasteInFlight = true;
    pasteError = "";
    error = "";
    try {
      await clipboardBridge.pasteRecords([...selectedIds], !combinedPasteAvailable);
      clearMultiSelection();
    } catch (reason) {
      pasteError = reason instanceof Error ? reason.message : String(reason);
    } finally {
      multiPasting = false;
      finishPaste();
    }
  }

  async function startContinuousPaste() {
    if (selectedItems.length === 0 || selectedItems.length !== selectedIds.length || multiPasting)
      return;
    multiPasting = true;
    error = "";
    try {
      await clipboardBridge.startContinuousPaste(
        selectedItems.map((item) => ({ id: item.id, preview: item.preview })),
      );
      clearMultiSelection();
    } catch (reason) {
      error = reason instanceof Error ? reason.message : String(reason);
    } finally {
      multiPasting = false;
    }
  }

  async function deleteSelectedItems() {
    if (selectedIds.length === 0 || multiPasting) return;
    if (!window.confirm(t("删除 {count} 项？", language, { count: selectedIds.length }))) return;
    multiPasting = true;
    error = "";
    try {
      await clipboardBridge.removeMany([...selectedIds]);
      clearMultiSelection();
      await load();
    } catch (reason) {
      error = reason instanceof Error ? reason.message : String(reason);
    } finally {
      multiPasting = false;
    }
  }

  async function pasteItem(item: ClipboardItem, mode: ClipboardPasteMode = "source") {
    if (ocrPasting || pasteInFlight || dragBusy || dragSession.suppressClick()) return;
    if (mode === "plain_text" && item.kind === "files") {
      error = uiTranslate("文件条目不能粘贴为文本", $uiLanguage);
      return;
    }
    const recognizingImage = mode === "plain_text" && item.kind === "image";
    pasteInFlight = true;
    pasteError = "";
    if (recognizingImage) {
      ocrPasting = true;
      error = "";
    }
    try {
      await clipboardBridge.pasteAs(item.id, mode);
    } catch (reason) {
      pasteError = reason instanceof Error ? reason.message : String(reason);
    } finally {
      if (recognizingImage) ocrPasting = false;
      finishPaste();
    }
  }

  async function typeItemAsKeys(item: ClipboardItem) {
    if (ocrPasting || pasteInFlight || dragBusy || dragSession.suppressClick()) return;
    pasteInFlight = true;
    pasteError = "";
    try {
      await clipboardBridge.typeAsKeys(item.id);
    } catch (reason) {
      pasteError = reason instanceof Error ? reason.message : String(reason);
    } finally {
      finishPaste();
    }
  }

  async function copyItem(item: ClipboardItem) {
    try {
      await clipboardBridge.copy(item.id);
      await clipboardBridge.hide();
    } catch (reason) {
      error = reason instanceof Error ? reason.message : String(reason);
    }
  }

  async function toggleFavorite(item: ClipboardItem) {
    try {
      await clipboardBridge.setFavorite(item.id, !item.favorite);
      history = {
        ...history,
        entries: history.entries.map((entry) =>
          entry.id === item.id ? { ...entry, favorite: !entry.favorite } : entry,
        ),
      };
      if (filter === "favorites" && item.favorite) {
        await load();
        focusSelectedRow();
      }
    } catch (reason) {
      error = reason instanceof Error ? reason.message : String(reason);
    }
  }

  async function beginPreview(item: ClipboardItem) {
    const generation = ++previewGeneration;
    previewingItem = item;
    previewModel = null;
    previewError = "";
    pasteError = "";
    previewActionBusy = false;
    previewLoading = (item.kind === "text" || item.kind === "html") && !item.sensitive;
    previewDialogOpen = true;
    if (!previewLoading) return;
    try {
      const model = await clipboardBridge.textPreview(item);
      if (generation === previewGeneration && previewDialogOpen) previewModel = model;
    } catch (reason) {
      if (generation === previewGeneration)
        previewError = reason instanceof Error ? reason.message : String(reason);
    } finally {
      if (generation === previewGeneration) previewLoading = false;
    }
  }

  async function maybeLoadMore() {
    if (nearby) {
      if (!windowVisible || loading || loadingMore || locating || navigationError || !scrollElement)
        return;
      if (nearby.newerCursor && scrollTop < viewportHeight * 0.75) await loadTimelinePage(true);
      else if (
        nearby.olderCursor &&
        scrollElement.scrollHeight - (scrollTop + viewportHeight) < viewportHeight * 1.5
      )
        await loadTimelinePage(false);
      return;
    }
    if (locating) return;
    if (!windowVisible || loading || loadingMore || !history.nextCursor || !scrollElement) return;
    const remaining = scrollElement.scrollHeight - (scrollTop + viewportHeight);
    if (remaining > viewportHeight * 1.5) return;
    await load({ append: true, cursor: history.nextCursor });
  }

  async function moveSelection(delta: -1 | 1, focusResult = keyboardMode === "results") {
    if (history.entries.length === 0) return;
    let currentIndex = selectedIndex >= 0 ? selectedIndex : visibleStartIndex;
    const currentId = history.entries[currentIndex]?.id;
    if (
      nearby &&
      ((delta < 0 && currentIndex === 0) ||
        (delta > 0 && currentIndex === history.entries.length - 1))
    ) {
      await loadTimelinePage(delta < 0);
      currentIndex = Math.max(0, ensureHeightIndex().indexOf(currentId));
    } else if (
      !nearby &&
      delta > 0 &&
      currentIndex >= history.entries.length - 1 &&
      history.nextCursor
    ) {
      await load({ append: true, cursor: history.nextCursor });
    }
    const nextIndex = Math.min(history.entries.length - 1, Math.max(0, currentIndex + delta));
    const item = history.entries[nextIndex];
    selectIndex(nextIndex);
    if (!windowsClipboard && focusResult && item)
      requestAnimationFrame(() => rowElement(item)?.focus({ preventScroll: true }));
  }

  function scrollByViewport(direction: -1 | 1) {
    positionAnchor = null;
    if (!scrollElement) return;
    const behavior = window.matchMedia("(prefers-reduced-motion: reduce)").matches
      ? "auto"
      : "smooth";
    scrollElement.scrollBy({ top: direction * Math.max(1, viewportHeight), behavior });
  }

  function handleListScroll() {
    scrollTop = scrollElement?.scrollTop ?? 0;
    scheduleListMetricsUpdate();
  }

  function handlePreviewKeyDown(event: KeyboardEvent): boolean {
    if (!previewDialogOpen) return false;
    const action = resolvePreviewKeyboardAction(event);
    if (!action) return false;
    // Reserve Space before focused controls or rendered content can consume it.
    event.preventDefault();
    event.stopImmediatePropagation();
    if (action === "close") previewDialogOpen = false;
    return true;
  }

  function handleKeyDown(event: KeyboardEvent) {
    // Let the IME confirm text before menus, multi-paste or shortcuts see Enter.
    if (isClipboardCompositionEvent(event)) return;
    if (handleInlineMenuKey(event)) return;
    if (
      captureIds.length > 0 ||
      filter === "collections" ||
      collectionEditing ||
      (event.target instanceof Element && event.target.closest(".collection-panel"))
    )
      return;
    // Native navigation keys call this directly instead of dispatching a DOM event.
    if (handlePreviewKeyDown(event)) return;
    if (dragBusy) {
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        dragSession.cancel();
      }
      return;
    }
    if (event.key === "Escape") {
      if (selectedIds.length > 0) {
        event.preventDefault();
        clearMultiSelection();
        return;
      }
      if (previewDialogOpen) {
        previewDialogOpen = false;
        return;
      }
      if (editDialogOpen) {
        editDialogOpen = false;
        return;
      }
      if (labelDialogOpen) {
        labelDialogOpen = false;
        return;
      }
      if (labelFilterOpen) {
        closeLabelFilter({ restoreFocus: true });
        return;
      }
      if (nearby) {
        event.preventDefault();
        void returnToSearch();
        return;
      }
      event.preventDefault();
      void clipboardBridge.hide();
      return;
    }
    if (previewDialogOpen || editDialogOpen || labelDialogOpen) return;

    const target = event.target;
    const editingTarget =
      target instanceof HTMLInputElement ||
      target instanceof HTMLTextAreaElement ||
      target instanceof HTMLSelectElement ||
      (target instanceof HTMLElement && target.isContentEditable);
    if (!editingTarget && !event.metaKey && !event.ctrlKey && !event.altKey && event.key === "#") {
      event.preventDefault();
      void toggleLabelFilter();
      return;
    }
    if (editingTarget && target !== searchInput) return;
    const element = target instanceof Element ? target : null;
    const rowTarget = element?.closest(".clipboard-row");
    if (element?.closest(".file-preview button") && (event.key === "Enter" || event.key === " "))
      return;
    if (!editingTarget && !rowTarget && element?.closest("button, select, [role='option']")) return;

    if (
      (event.metaKey || event.ctrlKey) &&
      !event.altKey &&
      !event.shiftKey &&
      event.code === "KeyA" &&
      target !== searchInput
    ) {
      event.preventDefault();
      selectedIds = appendSelectedIds(
        selectedIds,
        history.entries.map((item) => item.id),
      );
      selectedId = null;
      keyboardMode = "results";
      return;
    }

    if (selectedIds.length > 0 && event.key === "Enter" && !event.altKey) {
      event.preventDefault();
      void pasteSelectedItems();
      return;
    }

    const mode: ClipboardKeyboardMode =
      target === searchInput ? "search" : rowTarget ? "results" : keyboardMode;
    const action = resolveClipboardKeyboardAction(event, mode);
    if (!action) return;
    event.preventDefault();

    if (action.type === "focusSearch") {
      void focusSearch({ select: event.code === "KeyF" }).catch(console.error);
    } else if (action.type === "cancelSearch") {
      cancelSearch();
    } else if (action.type === "focusResults") {
      if (windowsClipboard) {
        searchInput?.blur();
        void focusController?.editing(false);
      }
      focusSelectedRow();
    } else if (action.type === "move") {
      void moveSelection(action.delta, mode === "results");
    } else if (action.type === "page") {
      scrollByViewport(action.direction);
    } else if (action.type === "paste" && selectedItem) {
      void pasteItem(selectedItem, action.plainText ? "plain_text" : "source");
    } else if (action.type === "pasteRank" && selectedIds.length === 0) {
      const id = quickPasteIds[action.index];
      const item = history.entries[ensureHeightIndex().indexOf(id)];
      if (item) void pasteItem(item);
    } else if (action.type === "copy" && selectedItem) {
      void copyItem(selectedItem);
    } else if (action.type === "favorite" && selectedItem) {
      void toggleFavorite(selectedItem);
    } else if (action.type === "edit" && selectedItem) {
      void beginEdit(selectedItem);
    } else if (action.type === "labels" && selectedItem) {
      void beginLabels(selectedItem);
    } else if (action.type === "preview" && selectedItem && !event.repeat) {
      void beginPreview(selectedItem);
    } else if (action.type === "actions") {
      openSelectedActions();
    }
  }

  async function beginEdit(item: ClipboardItem, confirmed = false) {
    if (!item.available || item.kind === "files") {
      error = "此条目暂不支持编辑。";
      return;
    }
    if (item.kind === "html" && !confirmed) {
      editingItem = item;
      editDialogOpen = true;
      return;
    }
    try {
      await clipboardBridge.openEditor(item.id, item.kind === "html");
      editDialogOpen = false;
      previewDialogOpen = false;
    } catch (reason) {
      error = reason instanceof Error ? reason.message : String(reason);
    }
  }

  async function beginSegments(item: ClipboardItem) {
    if (item.kind !== "text" && item.kind !== "html") return;
    await beginPreview(item);
  }

  async function copySegment(content: string) {
    if (previewActionBusy) return;
    previewActionBusy = true;
    try {
      await clipboardBridge.copyText(content);
      previewDialogOpen = false;
    } catch (reason) {
      previewError = reason instanceof Error ? reason.message : String(reason);
      error = previewError;
    } finally {
      previewActionBusy = false;
    }
  }

  async function pasteSegment(content: string) {
    if (previewActionBusy || pasteInFlight) return;
    previewActionBusy = true;
    pasteInFlight = true;
    pasteError = "";
    try {
      await clipboardBridge.pasteText(content);
      previewDialogOpen = false;
    } catch (reason) {
      previewError = reason instanceof Error ? reason.message : String(reason);
      pasteError = previewError;
    } finally {
      previewActionBusy = false;
      finishPaste();
    }
  }

  async function beginLabels(item: ClipboardItem) {
    managingLabels = false;
    labelingItem = item;
    labels = await clipboardBridge.labels();
    selectedLabelIds = item.labels.map((label) => label.id);
    newLabelName = "";
    newLabelColor = "#5B5FF0";
    labelDialogOpen = true;
  }

  async function openContextMenu(event: MouseEvent, item: ClipboardItem) {
    event.preventDefault();
    event.stopPropagation();
    const generation = ++contextMenuGeneration;
    closeInlineContextMenu();
    openingContextMenu = true;
    deferHistoryRefresh();
    selectedId = item.id;
    keyboardMode = "results";
    try {
      // Capture the target once for this menu, including when launched outside Recents.
      const target = await clipboardBridge.targetApplication();
      const [currentLabels, pins] = await Promise.all([
        labels.length ? Promise.resolve(labels) : clipboardBridge.labels(),
        target ? clipboardBridge.appPins(target.id) : Promise.resolve([]),
      ]);
      if (!windowVisible || generation !== contextMenuGeneration) return;
      labels = currentLabels;
      await showClipboardContextMenu(event, item, labels, nearbyPeers, language, {
        application: target,
        appPinned: pins.some((pin) => pin.id === item.id),
        pinApplication: async (pinned) => {
          if (!target) return;
          await clipboardBridge.setAppPin(item.id, target.id, pinned);
          await load();
        },
        error: (reason) => {
          error = reason instanceof Error ? reason.message : String(reason);
        },
        nearby:
          !loading && !locating && search === debouncedSearch && debouncedSearch.trim()
            ? () => viewNearby(item)
            : undefined,
        collect: () => collectHistory([item.id], "add"),
        reload: load,
        edit: () => beginEdit(item),
        original: editOrigins.has(item.id)
          ? () => viewOriginal(editOrigins.get(item.id)!)
          : undefined,
        segment: () => beginSegments(item),
        manageLabels: () => beginLabels(item),
        paste: (mode) => pasteItem(item, mode),
        typeAsKeys: () => typeItemAsKeys(item),
        sendFiles: async (peerId) => {
          await clipboardBridge.sendFiles(item.id, peerId);
        },
      });
    } catch (reason) {
      error = reason instanceof Error ? reason.message : String(reason);
    } finally {
      if (generation === contextMenuGeneration) {
        openingContextMenu = false;
        if (windowVisible && historyRefreshPending) requestHistoryRefresh();
      }
    }
  }

  function openSelectedActions() {
    if (!selectedItem) return;
    const bounds = rowElement(selectedItem)?.getBoundingClientRect();
    const event = new MouseEvent("contextmenu", {
      clientX: bounds ? Math.min(bounds.right - 24, window.innerWidth - 24) : window.innerWidth / 2,
      clientY: bounds ? Math.min(bounds.top + 42, window.innerHeight - 80) : window.innerHeight / 2,
    });
    void openContextMenu(event, selectedItem);
  }

  async function saveLabels() {
    if (managingLabels) {
      labelDialogOpen = false;
      return;
    }
    if (!labelingItem) return;
    await clipboardBridge.setLabels(labelingItem.id, selectedLabelIds);
    labelDialogOpen = false;
    await load();
  }

  async function createLabel() {
    if (!newLabelName.trim()) return;
    const created = await clipboardBridge.createLabel(newLabelName.trim(), newLabelColor);
    labels = [...labels, created];
    if (!managingLabels) selectedLabelIds = [...selectedLabelIds, created.id];
    newLabelName = "";
    requestAnimationFrame(() => newLabelInput?.focus());
  }

  function handleNewLabelKeyDown(event: KeyboardEvent) {
    if (event.key !== "Enter" || !newLabelName.trim()) return;
    event.preventDefault();
    void createLabel();
  }

  async function deleteLabel(labelId: string) {
    await clipboardBridge.deleteLabel(labelId);
    labels = labels.filter((label) => label.id !== labelId);
    selectedLabelIds = selectedLabelIds.filter((id) => id !== labelId);
    if (selectedLabelFilter === labelId) selectedLabelFilter = null;
    await load();
  }

  function toggleLabel(labelId: string) {
    selectedLabelIds = selectedLabelIds.includes(labelId)
      ? selectedLabelIds.filter((id) => id !== labelId)
      : [...selectedLabelIds, labelId];
  }

  async function openLabelManager() {
    closeLabelFilter();
    managingLabels = true;
    labelingItem = null;
    selectedLabelIds = [];
    newLabelName = "";
    newLabelColor = "#5B5FF0";
    labels = await clipboardBridge.labels().catch(() => labels);
    labelDialogOpen = true;
  }

  async function toggleWindowPinned() {
    const pinned = !windowPinned;
    windowPinned = pinned;
    try {
      await clipboardBridge.setPinnedWindow(pinned);
    } catch (reason) {
      windowPinned = !pinned;
      error = reason instanceof Error ? reason.message : String(reason);
    }
  }

  function startWindowDrag(event: MouseEvent) {
    if (event.button !== 0 || (event.target as HTMLElement).closest("button, input, label, a"))
      return;
    const resizeEdge = 10;
    if (
      event.clientX <= resizeEdge ||
      event.clientY <= resizeEdge ||
      window.innerWidth - event.clientX <= resizeEdge ||
      window.innerHeight - event.clientY <= resizeEdge
    )
      return;
    void clipboardBridge.startDragging();
  }

  function suppressWebviewContextMenu(event: MouseEvent) {
    event.preventDefault();
  }

  function closeLabelFilter({ restoreFocus = false } = {}) {
    window.clearTimeout(labelFilterCloseTimer);
    labelFilterCloseTimer = undefined;
    labelFilterOpen = false;
    labelFilterPinned = false;
    labelSearch = "";
    activeLabelOptionIndex = 0;
    if (restoreFocus) requestAnimationFrame(() => moreLabelsButton?.focus());
  }

  async function openLabelFilter({ focusSearch = false } = {}) {
    window.clearTimeout(labelFilterCloseTimer);
    labelFilterCloseTimer = undefined;
    if (!labelFilterOpen) {
      labelFilterOpen = true;
      labelSearch = "";
      const selectedIndex = labels.findIndex((label) => label.id === selectedLabelFilter);
      activeLabelOptionIndex = selectedIndex < 0 ? 0 : selectedIndex + 1;
      await tick();
    }
    if (focusSearch) labelSearchInput?.focus();
  }

  function scheduleLabelFilterClose() {
    if (labelFilterPinned) return;
    window.clearTimeout(labelFilterCloseTimer);
    labelFilterCloseTimer = window.setTimeout(() => closeLabelFilter(), 140);
  }

  async function toggleLabelFilter() {
    window.clearTimeout(labelFilterCloseTimer);
    labelFilterCloseTimer = undefined;
    if (labelFilterOpen && labelFilterPinned) {
      closeLabelFilter();
      return;
    }
    labelFilterPinned = true;
    await openLabelFilter({ focusSearch: true });
  }

  function selectLabelFilter(labelId: string | null, toggle = false) {
    abandonNearby();
    const nextLabelId = toggle && selectedLabelFilter === labelId ? null : labelId;
    selectedLabelFilter = nextLabelId;
    closeLabelFilter();
    loadedQueryKey = null;
    reloadForQuery(filter, debouncedSearch, selectedLabelFilter);
  }

  function updateActiveLabelOption() {
    const selectedIndex = filteredLabels.findIndex((label) => label.id === selectedLabelFilter);
    activeLabelOptionIndex = showAllLabelOption ? Math.max(0, selectedIndex + 1) : 0;
  }

  function handleLabelSearchKeyDown(event: KeyboardEvent) {
    const optionOffset = showAllLabelOption ? 1 : 0;
    const optionCount = filteredLabels.length + optionOffset;
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      if (optionCount === 0) return;
      event.preventDefault();
      const delta = event.key === "ArrowDown" ? 1 : -1;
      activeLabelOptionIndex = (activeLabelOptionIndex + delta + optionCount) % optionCount;
      return;
    }
    if (event.key === "Enter") {
      if (optionCount === 0) return;
      event.preventDefault();
      const labelId =
        showAllLabelOption && activeLabelOptionIndex === 0
          ? null
          : (filteredLabels[activeLabelOptionIndex - optionOffset]?.id ?? null);
      selectLabelFilter(labelId);
      return;
    }
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      closeLabelFilter({ restoreFocus: true });
    }
  }

  function windowDrag(node: HTMLElement) {
    node.addEventListener("mousedown", startWindowDrag);
    return { destroy: () => node.removeEventListener("mousedown", startWindowDrag) };
  }
</script>

<svelte:window oncontextmenu={suppressWebviewContextMenu} />

<main
  class="clipboard-window"
  class:collection-editing={collectionEditing || captureIds.length > 0}
  class:capture-mode={captureIds.length > 0}
  class:collection-mode={filter === "collections"}
>
  <header class="clipboard-header drag-region" use:windowDrag>
    <button
      class:active={windowPinned}
      class="icon-button pin-button"
      type="button"
      aria-label={tr(windowPinned ? "取消锁定窗口" : "锁定窗口", language)}
      aria-pressed={windowPinned}
      title={tr(windowPinned ? "已锁定，失焦后保持显示" : "锁定后失焦不隐藏", language)}
      on:click={toggleWindowPinned}
    >
      <PushPin size={18} weight={windowPinned ? "fill" : "regular"} />
    </button>
    <label class:keyboard-active={keyboardMode === "search"} class="clipboard-search">
      <input
        bind:this={searchInput}
        bind:value={search}
        placeholder={tr("输入开始搜索…", language)}
        on:input={handleSearchInput}
        on:focus={() => (keyboardMode = "search")}
      />
      <kbd>{primaryShortcutLabel}F</kbd>
    </label>
    <button
      class="icon-button search-button"
      type="button"
      aria-label={tr("搜索", language)}
      on:click={() => void focusSearch()}><MagnifyingGlass size={20} /></button
    >
    <span class="brand-mark" aria-label="ArcRelay"><BrandLogo size={23} /></span>
  </header>

  <nav class="clipboard-filters" aria-label={tr("剪贴板类型", language)}>
    <div class="filter-group">
      {#each filters as item (item.id)}
        <button
          type="button"
          class:active={filter === item.id}
          class="filter-button"
          aria-label={tr(item.label, language)}
          title={tr(item.label, language)}
          on:click={() => changeFilter(item.id)}
        >
          <svelte:component this={item.icon} size={item.size} weight={item.weight} />
        </button>
      {/each}
    </div>
    <div class="label-filter-toolbar" aria-label={uiTranslate("标签筛选", $uiLanguage)}>
      <span class="label-filter-divider" aria-hidden="true"></span>
      <div
        class:open={labelFilterOpen}
        class:filtered={selectedLabelFilter !== null}
        class="label-filter-control"
        role="group"
        aria-label={uiTranslate("更多标签", $uiLanguage)}
        use:dismissibleDropdown={{ open: labelFilterOpen, close: closeLabelFilter }}
        on:mouseenter={() => void openLabelFilter()}
        on:mouseleave={scheduleLabelFilterClose}
      >
        <button
          bind:this={moreLabelsButton}
          class="label-filter-button"
          type="button"
          aria-label={uiTranslate("更多标签", $uiLanguage)}
          title={uiTranslate("更多标签", $uiLanguage)}
          aria-haspopup="dialog"
          aria-expanded={labelFilterOpen}
          on:click={() => void toggleLabelFilter()}
        >
          <Tag size={18} weight={selectedLabelFilter ? "fill" : "regular"} />
          <span class="label-filter-button-text">
            {selectedLabel?.name ?? uiTranslate("全部标签", $uiLanguage)}
          </span>
          <CaretDown class="label-filter-caret" size={13} weight="bold" />
          {#if labels.length > 0}
            <span class="label-filter-count" aria-hidden="true">{labels.length}</span>
          {/if}
        </button>
        {#if labelFilterOpen}
          <div
            class="label-filter-menu"
            role="dialog"
            aria-label={uiTranslate("更多标签", $uiLanguage)}
          >
            <strong class="label-filter-menu-title">{uiTranslate("全部标签", $uiLanguage)}</strong>
            <label class="label-filter-search">
              <MagnifyingGlass size={15} />
              <input
                bind:this={labelSearchInput}
                bind:value={labelSearch}
                placeholder={uiTranslate("搜索标签", $uiLanguage)}
                on:input={updateActiveLabelOption}
                on:keydown={handleLabelSearchKeyDown}
              />
              {#if labelSearch}
                <button
                  type="button"
                  aria-label={tr("清除", language)}
                  title={tr("清除", language)}
                  on:click={() => {
                    labelSearch = "";
                    updateActiveLabelOption();
                    labelSearchInput?.focus();
                  }}><X size={13} /></button
                >
              {/if}
            </label>
            <div
              class="label-filter-options"
              role="listbox"
              aria-label={uiTranslate("全部标签", $uiLanguage)}
            >
              {#if showAllLabelOption}
                <button
                  class:active={activeLabelOptionIndex === 0}
                  type="button"
                  role="option"
                  aria-selected={selectedLabelFilter === null}
                  on:mouseenter={() => (activeLabelOptionIndex = 0)}
                  on:click={() => selectLabelFilter(null)}
                >
                  <Tag size={15} /><span>{uiTranslate("全部标签", $uiLanguage)}</span>
                  {#if selectedLabelFilter === null}<Check size={14} weight="bold" />{/if}
                </button>
              {/if}
              {#each filteredLabels as label, index (label.id)}
                <button
                  class:active={activeLabelOptionIndex === index + (showAllLabelOption ? 1 : 0)}
                  type="button"
                  role="option"
                  aria-selected={selectedLabelFilter === label.id}
                  on:mouseenter={() =>
                    (activeLabelOptionIndex = index + (showAllLabelOption ? 1 : 0))}
                  on:click={() => selectLabelFilter(label.id)}
                >
                  <span class="label-filter-dot" style:--label-color={label.color}></span><span
                    >{label.name}</span
                  >
                  {#if selectedLabelFilter === label.id}<Check size={14} weight="bold" />{/if}
                </button>
              {:else}
                <div class="label-filter-no-results" role="status">
                  <strong>{uiTranslate("没有匹配的标签", $uiLanguage)}</strong>
                  <span>{uiTranslate("输入其他名称试试", $uiLanguage)}</span>
                </div>
              {/each}
            </div>
            <div class="label-filter-hint">
              <kbd>↑↓</kbd><span>{uiTranslate("选择", $uiLanguage)}</span><kbd>Enter</kbd><span
                >{uiTranslate("确认", $uiLanguage)}</span
              ><kbd>Esc</kbd><span>{uiTranslate("关闭", $uiLanguage)}</span>
            </div>
            <button
              class="manage-labels-button"
              type="button"
              on:click={() => void openLabelManager()}
              >{uiTranslate("管理标签", $uiLanguage)}</button
            >
          </div>
        {/if}
      </div>
    </div>
  </nav>

  <div class="clipboard-navigation">
    {#if nearby}
      <div class="nearby-navigation">
        <button
          type="button"
          class="nearby-back"
          on:click={returnToSearch}
          title={t("返回搜索：{query}", language, { query: nearby.snapshot.search })}
        >
          <ArrowLeft size={16} /><span>{tr("返回搜索", language)}</span>
        </button>
        <div class="nearby-context" role="status" aria-live="polite">
          <strong
            >{t("{time} 附近", language, {
              time: timelineTimestamp(nearby.anchor.sortAtMs),
            })}</strong
          >
          <span
            >{tr(nearby.sortBy === "createdAt" ? "按首次记录时间" : "按最近使用时间", language)} · {tr(
              "全部类型与标签",
              language,
            )}</span
          >
        </div>
        {#if nearby.updated}
          <button
            type="button"
            class="nearby-update"
            disabled={loading || locating}
            on:click={refreshNearby}>{tr("历史有更新", language)}</button
          >
        {/if}
      </div>
    {/if}
    {#if locating}
      <div class="navigation-message" role="status">{tr("正在定位附近记录…", language)}</div>
    {/if}
    {#if navigationError}
      <div class="navigation-message navigation-error" role="alert">
        <span>{navigationError}</span>
        <button
          type="button"
          class="icon-button"
          aria-label={tr("关闭提示", language)}
          on:click={() => (navigationError = "")}><X size={16} /></button
        >
      </div>
    {/if}
    {#if dragError}
      <div class="clipboard-drag-notice" role="alert">
        <span>{dragError}</span>
        <button type="button" aria-label={tr("关闭", language)} on:click={() => (dragError = "")}
          ><X size={15} /></button
        >
      </div>
    {/if}
    {#if dragBusy}
      <div
        class="clipboard-drag-notice"
        role="status"
        aria-live="polite"
        data-drag-phase={dragPhase}
      >
        <span
          >{uiTranslate(
            dragPhase === "preparing"
              ? "正在准备拖放…"
              : dragPhase === "ready"
                ? "已准备好，请继续拖动"
                : "正在拖放…",
            $uiLanguage,
          )}
          {dragCount > 1 ? `(${dragCount})` : ""}</span
        >
      </div>
    {/if}
    {#if pasteError}
      <div class="navigation-message navigation-error" role="alert">
        <span>{pasteError}</span>
        <button
          type="button"
          class="icon-button"
          aria-label={tr("关闭提示", language)}
          on:click={() => (pasteError = "")}><X size={16} /></button
        >
      </div>
    {/if}
  </div>

  {#if captureIds.length}
    <CollectionCapture
      ids={captureIds}
      intent={captureIntent}
      onClose={() => void closeCollectionCapture()}
      onSaved={collectionCaptured}
    />
  {/if}
  {#if collectionToast}<div class="collection-toast" role="status">
      <Check size={18} />{collectionToast}
    </div>{/if}
  {#if filter === "collections"}
    <CollectionPanel
      targetName={targetApplication?.name ?? ""}
      search={debouncedSearch}
      bind:editing={collectionEditing}
      targetId={targetApplication?.id ?? ""}
      focusId={collectionFocus}
      onNotify={notifyCollection}
    />
  {:else}
    <section
      class:keyboard-active={keyboardMode === "results"}
      class="clipboard-list"
      aria-label={tr("剪贴板记录", language)}
      bind:this={scrollElement}
      aria-busy={loading || loadingMore || locating}
      on:scroll={handleListScroll}
      on:wheel|passive={releasePositionAnchor}
      on:touchstart|passive={releasePositionAnchor}
      on:pointerdown={() => {
        releasePositionAnchor();
        deferHistoryRefresh();
      }}
    >
      {#if loading && history.entries.length === 0}
        <div class="list-state loading-state">
          <span class="loading-spinner" aria-hidden="true"></span>
          <span>{tr("正在读取剪贴板…", language)}</span>
        </div>
      {:else if error}
        <div class="list-state error-state">{error}</div>
      {:else if history.entries.length === 0 && selectedLabel && !debouncedSearch.trim()}
        <div class="list-state label-filter-empty-state">
          <span class="label-filter-empty-icon" style:--label-color={selectedLabel.color}
            ><Tag size={30} /></span
          >
          <strong>{t("“{name}”标签下暂无内容", language, { name: selectedLabel.name })}</strong>
          <span>{uiTranslate("可以切换其他标签，或返回查看全部剪贴板记录。", $uiLanguage)}</span>
          <button type="button" on:click={() => selectLabelFilter(null)}
            >{uiTranslate("清除标签筛选", $uiLanguage)}</button
          >
        </div>
      {:else if history.entries.length === 0}
        <div class="list-state">{tr("没有找到剪贴板记录", language)}</div>
      {:else}
        <div
          class="clipboard-items"
          style:padding-top={`${virtualTopPadding}px`}
          style:padding-bottom={`${virtualBottomPadding}px`}
          use:observeListContent
        >
          {#each renderedEntries as entry (entry.item.id)}
            <div
              data-clipboard-id={entry.item.id}
              data-clipboard-index={entry.index}
              class="clipboard-item"
              class:timeline-target={nearby?.anchor.id === entry.item.id}
              aria-posinset={entry.index + 1}
              aria-setsize={history.entries.length}
              use:measureClipboardItem
            >
              <ClipboardRow
                item={entry.item}
                pinnedApplication={applicationPinIds.has(entry.item.id)
                  ? (targetApplication?.name ?? null)
                  : null}
                shortcutIndex={shortcutNumbers.get(entry.item.id) ?? null}
                shortcutModifier={rowShortcutModifier}
                selected={selectedId === entry.item.id}
                multiSelected={selectedOrders.has(entry.item.id)}
                multiSelectActive={selectedIds.length > 0}
                selectionOrder={selectedOrders.get(entry.item.id) ?? null}
                {language}
                timestamp={itemTimestamp(entry.item)}
                timelineTarget={nearby?.anchor.id === entry.item.id}
                edited={editOrigins.has(entry.item.id)}
                onEdit={() => void beginEdit(entry.item)}
                onPreview={() => void beginPreview(entry.item)}
                exactTime={Boolean(nearby)}
                previewActive={entry.index >= Math.max(0, visibleStartIndex - 2) &&
                  entry.index < visibleEndIndex + 2}
                onSelect={(event) => selectRow(event, entry.item)}
                onDragPress={(event) => beginRecordDrag(event, entry.item)}
                suppressDragClick={dragSession.suppressClick}
                onFocus={() => selectedIds.length === 0 && focusRow(entry.item)}
                onPaste={(plainText) =>
                  selectedIds.length > 0
                    ? void pasteSelectedItems()
                    : void pasteItem(entry.item, plainText ? "plain_text" : "source")}
                onContextMenu={(event) => void openContextMenu(event, entry.item)}
              />
            </div>
          {/each}
        </div>
      {/if}
    </section>
  {/if}

  {#if selectedIds.length > 0 && filter !== "collections"}
    <div class="multi-select-status" role="status" aria-live="polite">
      {t("已选 {count} 项 · 按 1 → {count} 处理", language, { count: selectedIds.length })}
    </div>
    <div
      class="multi-select-actions"
      role="toolbar"
      aria-label={uiTranslate("多选操作", $uiLanguage)}
      aria-orientation="vertical"
    >
      <button
        class="multi-action paste-action"
        type="button"
        disabled={multiPasting || !multiPasteAvailable}
        on:click={pasteSelectedItems}
        aria-label={uiTranslate("粘贴", $uiLanguage)}
        title={!multiPasteAvailable
          ? uiTranslate("多选粘贴仅支持可用的文本和图片", $uiLanguage)
          : combinedPasteAvailable
            ? uiTranslate("按选择顺序合并并粘贴", $uiLanguage)
            : uiTranslate("按选择顺序粘贴", $uiLanguage)}
        ><ClipboardText size={21} weight="bold" /><span class="multi-action-label"
          >{uiTranslate("粘贴", $uiLanguage)}</span
        ></button
      >
      <button
        class="multi-action continuous-action"
        type="button"
        disabled={multiPasting}
        on:click={startContinuousPaste}
        aria-label={uiTranslate("开始连续粘贴", $uiLanguage)}
        title={uiTranslate("每次按剪贴板快捷键粘贴下一项", $uiLanguage)}
        ><ListNumbers size={21} weight="bold" /><span class="multi-action-label"
          >{uiTranslate("连续粘贴", $uiLanguage)}</span
        ></button
      >
      <button
        class="multi-action collect-action"
        type="button"
        disabled={multiPasting || !combinedPasteAvailable || selectedIds.length > 64}
        on:click={() => collectHistory(selectedIds)}
        aria-label={uiTranslate("保存为集合", $uiLanguage)}
        title={selectedIds.length > 64
          ? "最多选择 64 条文本记录"
          : !combinedPasteAvailable
            ? "仅支持可用的文本记录，请取消图片、文件或不可用记录的选择"
            : "每条文本保存为一个内容项"}
        ><FolderPlus size={21} weight="bold" /><span class="multi-action-label"
          >{uiTranslate("保存为集合", $uiLanguage)}</span
        ></button
      >
      <div class="multi-action-divider" aria-hidden="true"></div>
      <button
        class="multi-action delete-action"
        type="button"
        disabled={multiPasting}
        on:click={deleteSelectedItems}
        aria-label={uiTranslate("删除所选", $uiLanguage)}
        title={uiTranslate("删除所选", $uiLanguage)}
        ><Trash size={21} weight="bold" /><span class="multi-action-label"
          >{uiTranslate("删除所选", $uiLanguage)}</span
        ></button
      >
      <button
        class="multi-action clear-selection"
        type="button"
        on:click={clearMultiSelection}
        aria-label={uiTranslate("取消选择", $uiLanguage)}
        title={uiTranslate("取消选择", $uiLanguage)}
        ><X size={21} weight="bold" /><span class="multi-action-label"
          >{uiTranslate("取消选择", $uiLanguage)}</span
        ></button
      >
    </div>
  {/if}

  {#if filter !== "collections"}
    <footer class="clipboard-footer drag-region" use:windowDrag>
      <div class:busy={ocrPasting} class="record-count">
        <strong>
          {#if ocrPasting}
            {uiTranslate("正在识别图片文字…", $uiLanguage)}
          {:else if loadingMore && nearby}
            {tr("正在读取附近记录…", language)}
          {:else if selectedLabel}
            {t("{name} · {count} 条", language, {
              name: selectedLabel.name,
              count: history.totalCount ?? history.entries.length,
            })}
          {:else}
            {t("共 {count} 条", language, { count: history.totalCount ?? history.entries.length })}
          {/if}
        </strong>
        {#if selectedLabel && !ocrPasting}
          <button
            class="clear-label-filter"
            type="button"
            aria-label={uiTranslate("清除标签筛选", $uiLanguage)}
            title={uiTranslate("清除标签筛选", $uiLanguage)}
            on:click={() => selectLabelFilter(null)}><X size={13} /></button
          >
        {/if}
      </div>
      <div class="footer-actions">
        <button
          class:loading
          class="icon-button"
          type="button"
          aria-label={tr("刷新", language)}
          aria-busy={loading}
          disabled={dragBusy}
          title={tr("刷新", language)}
          on:click={() => load()}><ClockCounterClockwise size={22} /></button
        >
        <span class="footer-action-divider" aria-hidden="true"></span>
        <button
          class="icon-button"
          type="button"
          aria-label={tr("隐藏", language)}
          title={tr("隐藏", language)}
          disabled={dragBusy}
          on:click={() => clipboardBridge.hide()}><X size={22} /></button
        >
      </div>
    </footer>
  {/if}

  <Dialog.Root bind:open={previewDialogOpen}>
    <Dialog.Portal>
      <Dialog.Overlay class="dialog-overlay" />
      <Dialog.Content
        class={`dialog-content clipboard-preview-dialog${imagePreviewReady ? " image-preview-dialog" : ""}`}
      >
        {#if imagePreviewReady}
          <div class="clipboard-preview-accessibility">
            <Dialog.Title>{uiTranslate("剪贴板预览", $uiLanguage)}</Dialog.Title>
            <Dialog.Description>
              {previewingItem?.sourceApp ?? tr("图片", language)}
            </Dialog.Description>
          </div>
        {:else}
          <div class="clipboard-preview-header">
            <div class="clipboard-preview-heading">
              <Dialog.Title class="dialog-title">
                {uiTranslate("剪贴板预览", $uiLanguage)}
              </Dialog.Title>
              {#if previewingItem}
                <Dialog.Description class="clipboard-preview-description">
                  {previewingItem.sourceApp ?? tr("此电脑", language)} · {previewTimestamp(
                    previewingItem,
                  )}
                </Dialog.Description>
              {/if}
            </div>
            <div class="clipboard-preview-header-actions">
              {#if previewingItem && previewingItem.kind !== "files"}<button
                  class="image-preview-header-paste"
                  disabled={!previewingItem.available || previewLoading}
                  on:click={() => beginEdit(previewingItem!)}
                  >{previewingItem.kind === "html" ? "编辑纯文本副本" : "编辑"}</button
                >{/if}
              <Dialog.Close
                class="segment-dialog-close"
                aria-label={tr("取消", language)}
                title={tr("取消", language)}><X size={17} /></Dialog.Close
              >
            </div>
          </div>
        {/if}
        <div
          class:structured-preview={previewingItem &&
            (previewingItem.kind === "text" || previewingItem.kind === "html") &&
            !previewingItem.sensitive}
          class:image-preview={previewingItem?.kind === "image" && !previewingItem.sensitive}
          class:files-preview={previewingItem?.kind === "files" && !previewingItem.sensitive}
          class="clipboard-preview-body"
        >
          {#if previewLoading}
            <div class="clipboard-preview-state">
              {uiTranslate("正在读取完整内容…", $uiLanguage)}
            </div>
          {:else if previewError && !previewModel}
            <div class="clipboard-preview-state error-state">{previewError}</div>
          {:else if previewingItem && (previewingItem.kind === "text" || previewingItem.kind === "html") && !previewingItem.sensitive}
            {#key previewingItem.id}
              <TextPreview
                model={previewModel!}
                item={previewingItem!}
                {language}
                busy={previewActionBusy}
                errorMessage={previewError}
                onCopy={copySegment}
                onPaste={pasteSegment}
                onDragAll={(event, mode) => beginRecordDrag(event, previewingItem!, mode, false)}
                onDragSelection={(event, text, mode, nativeSelection) =>
                  beginSelectedTextDrag(event, previewingItem!, text, mode, nativeSelection)}
                onNativeDragStart={() => dragSession.nativeDragStart()}
                onPasteAll={async () => {
                  await pasteItem(previewingItem!);
                  if (pasteError) previewError = pasteError;
                  else previewDialogOpen = false;
                }}
                onCopyAll={async () => {
                  await clipboardBridge.copy(previewingItem!.id);
                  previewDialogOpen = false;
                }}
              />
            {/key}
          {:else if previewingItem}
            <ContentPreview
              item={previewingItem}
              {language}
              interactiveImage={true}
              detailedFiles={true}
              imageSelectionBusy={previewActionBusy}
              onCopyImageText={copySegment}
              onPasteImageText={pasteSegment}
              onDragImage={(event) => beginRecordDrag(event, previewingItem!, "auto", false)}
            />
          {/if}
        </div>
        {#if previewingItem?.kind === "files" && pasteError}
          <div class="file-preview-paste-error" role="alert">{pasteError}</div>
        {/if}
        {#if !imagePreviewReady && (!previewingItem || previewLoading || (previewError && !previewModel) || previewingItem.sensitive || (previewingItem.kind !== "text" && previewingItem.kind !== "html"))}
          <div class="dialog-actions">
            <Dialog.Close class="dialog-button">{uiTranslate("返回", $uiLanguage)}</Dialog.Close>
            {#if previewingItem}
              <button
                class="dialog-button primary"
                type="button"
                disabled={previewActionBusy ||
                  pasteInFlight ||
                  dragBusy ||
                  !previewingItem.available ||
                  (previewingItem.kind === "files" && previewingItem.itemCount === 0)}
                on:click={async () => {
                  await pasteItem(previewingItem!);
                  if (previewingItem?.kind === "files" && !pasteError) previewDialogOpen = false;
                }}
              >
                {previewingItem.kind === "files" && previewingItem.itemCount > 1
                  ? t("插入全部 {count} 个文件", language, { count: previewingItem.itemCount })
                  : previewingItem.kind === "text" || previewingItem.kind === "html"
                    ? uiTranslate("粘贴全文", $uiLanguage)
                    : uiTranslate("插入", $uiLanguage)}
              </button>
            {/if}
          </div>
        {/if}
      </Dialog.Content>
    </Dialog.Portal>
  </Dialog.Root>

  <Dialog.Root bind:open={editDialogOpen}>
    <Dialog.Portal
      ><Dialog.Overlay class="dialog-overlay" /><Dialog.Content class="dialog-content">
        <Dialog.Title class="dialog-title">编辑纯文本副本？</Dialog.Title>
        <Dialog.Description
          >富文本样式、链接格式和嵌入图片不会保留。保存将新增一条纯文本记录，原记录仍会保留。</Dialog.Description
        >
        <div class="dialog-actions">
          <Dialog.Close class="dialog-button">取消</Dialog.Close><button
            class="dialog-button primary"
            on:click={() => editingItem && beginEdit(editingItem, true)}>编辑纯文本副本</button
          >
        </div>
      </Dialog.Content></Dialog.Portal
    >
  </Dialog.Root>

  <ClipboardLabelDialog
    bind:open={labelDialogOpen}
    bind:labels
    bind:selectedLabelIds
    bind:newLabelName
    bind:newLabelColor
    bind:newLabelInput
    manageOnly={managingLabels}
    {language}
    onSave={saveLabels}
    onCreate={createLabel}
    onDelete={deleteLabel}
    onToggle={toggleLabel}
    onNewLabelKeyDown={handleNewLabelKeyDown}
  />
</main>
<InlineContextMenu />

<style>
  .clipboard-window.capture-mode > :global(:not(.collection-capture)) {
    display: none;
  }
  .clipboard-window.collection-mode :global(.label-filter-toolbar) {
    display: none;
  }
  .clipboard-window.collection-mode {
    grid-template-rows: 60px 60px auto minmax(0, 1fr);
  }
  .clipboard-window.collection-editing {
    grid-template-rows: minmax(0, 1fr);
  }
  .clipboard-window.collection-editing :global(.clipboard-header),
  .clipboard-window.collection-editing :global(.clipboard-filters),
  .clipboard-window.collection-editing :global(.clipboard-navigation) {
    display: none;
  }
</style>

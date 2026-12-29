import type {
  ClipboardEditorDraft,
  ClipboardEditorSnapshot,
  ClipboardTextFormat,
} from "../../ipc/generated";
import * as preview from "./mock";
export const editorBridge = {
  snapshot: async (): Promise<ClipboardEditorSnapshot> => preview.snapshot(),
  preview: async (source: string, format: ClipboardTextFormat) => preview.preview(source, format),
  save: async (draft: ClipboardEditorDraft) => preview.save(draft),
  copy: async () => preview.copy(),
  close: async () => window.close(),
  access: async () => {},
};

import { get } from "svelte/store";
import { language } from "../i18n";
import { diagnosticMessage } from "../diagnosticMessages";

import type { CommandMap, EventMap, IpcError } from "./generated";

export class CommandError extends Error {
  override toString() {
    return diagnosticMessage(this.message, get(language));
  }
  readonly code: IpcError["code"];
  readonly retryable: boolean;
  readonly recoveryAction: IpcError["recoveryAction"];
  readonly errorId?: string;
  constructor(error: IpcError) {
    super(error.message);
    this.name = "CommandError";
    this.code = error.code;
    this.retryable = error.retryable;
    this.recoveryAction = error.recoveryAction;
    this.errorId = error.errorId ?? undefined;
  }
}
export function isCommandError(error: unknown, code: IpcError["code"]): error is CommandError {
  return error instanceof CommandError && error.code === code;
}
type Result<C extends keyof CommandMap> = CommandMap[C]["result"] extends null
  ? void
  : CommandMap[C]["result"];
export async function invoke<C extends keyof CommandMap>(
  command: C,
  ...args: keyof CommandMap[C]["args"] extends never ? [] : [CommandMap[C]["args"]]
): Promise<Result<C>> {
  throw new Error(`Desktop command unavailable in the browser preview: ${command}`);
}

export async function listen<E extends keyof EventMap>(
  event: E,
  handler: (event: { payload: EventMap[E] }) => void,
) {
  const receive = (e: Event) => handler({ payload: (e as CustomEvent<EventMap[E]>).detail });
  window.addEventListener(event, receive);
  return () => window.removeEventListener(event, receive);
}

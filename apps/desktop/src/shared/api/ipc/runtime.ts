import { invoke } from "@tauri-apps/api/core";
import {
  formatCoreErrorReason,
  VI_CORE_ERROR_REASONS,
  VI_CORE_ERRORS,
} from "@/shared/i18n/error-dictionary";
import type { CoreCommand, CoreErrorCode, CoreErrorReason } from "@/shared/types/ipc.generated";

declare global {
  interface Window {
    __TAURI_INTERNALS__?: unknown;
  }
}

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && Boolean(window.__TAURI_INTERNALS__);
}

function isCoreErrorCode(value: unknown): value is CoreErrorCode {
  return typeof value === "string" && Object.hasOwn(VI_CORE_ERRORS, value);
}

function isCoreErrorReason(value: unknown): value is CoreErrorReason {
  return typeof value === "string" && Object.hasOwn(VI_CORE_ERROR_REASONS, value);
}

function normalizeErrorParams(value: unknown): Record<string, string> | null {
  if (!value || typeof value !== "object" || Array.isArray(value)) {
    return null;
  }
  const out: Record<string, string> = {};
  for (const [k, v] of Object.entries(value as Record<string, unknown>)) {
    if (typeof v === "string") {
      out[k] = v;
    }
  }
  return Object.keys(out).length > 0 ? out : null;
}

export function formatIpcError(err: unknown): string {
  if (err && typeof err === "object") {
    const record = err as { code?: unknown; message?: unknown; reason?: unknown; params?: unknown };
    if (isCoreErrorReason(record.reason)) {
      return formatCoreErrorReason(record.reason, normalizeErrorParams(record.params));
    }
    const message = typeof record.message === "string" ? record.message.trim() : "";
    if (message.length > 0) {
      return message;
    }
    if (isCoreErrorCode(record.code)) {
      return VI_CORE_ERRORS[record.code];
    }
    if (!(err instanceof Error)) {
      return VI_CORE_ERRORS.Internal;
    }
  }
  if (err instanceof Error) {
    return err.message.trim() || String(err);
  }
  return String(err).trim();
}

type IpcErrorHandler = (message: string) => void;
let ipcErrorHandler: IpcErrorHandler | null = null;

export function setIpcErrorHandler(handler: IpcErrorHandler | null): void {
  ipcErrorHandler = handler;
}

export async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (!isTauriRuntime()) {
    throw new Error("Ứng dụng cần chạy bên trong cửa sổ Tauri AloLite.");
  }
  return invoke<T>(cmd, args);
}

export async function dispatch(cmd: CoreCommand): Promise<void> {
  if (!isTauriRuntime()) {
    return;
  }
  try {
    await invoke<void>("dispatch_command", { cmd });
  } catch (err) {
    ipcErrorHandler?.(formatIpcError(err));
  }
}

export async function dispatchStrict(cmd: CoreCommand): Promise<void> {
  if (!isTauriRuntime()) {
    return;
  }
  await invoke<void>("dispatch_command", { cmd });
}

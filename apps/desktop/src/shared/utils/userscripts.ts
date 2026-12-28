/**
 * Pure metadata parsing, GM_* storage shim, and enable/disable lifecycle helpers (#369).
 */

import { EXTENSIONS_STORAGE_KEY, GM_VALUES_STORAGE_KEY } from "./userscripts.constants";

interface ExtensionItem {
  id: string;
  kind: "userscript" | "css";
  fileName: string;
  name: string;
  version: string;
  description: string;
  author: string;
  enabled: boolean;
  source: string;
  addedAt: number;
}

interface ExtensionMetadata {
  name: string;
  version: string;
  description: string;
  author: string;
}

export function classifyExtensionKind(fileName: string): "userscript" | "css" | null {
  const lower = fileName.trim().toLowerCase();
  if (lower.endsWith(".css")) return "css";
  if (lower.endsWith(".user.js") || lower.endsWith(".js")) return "userscript";
  return null;
}

export function parseUserscriptMetadata(source: string, fallbackName: string): ExtensionMetadata {
  const cleanFallback = fallbackName.replace(/\.(user\.js|js|css)$/i, "") || fallbackName;
  const meta: ExtensionMetadata = {
    name: cleanFallback,
    version: "1.0.0",
    description: "",
    author: "",
  };

  const blockMatch = /\/\/\s*==UserScript==([\s\S]*?)\/\/\s*==\/UserScript==/i.exec(source);
  if (!blockMatch) {
    return meta;
  }

  const blockBody = blockMatch[1];
  if (!blockBody) {
    return meta;
  }

  const lines = blockBody.split(/\r?\n/);
  for (const line of lines) {
    const tagMatch = /^\/\/\s*@([a-zA-Z0-9_-]+)\s+(.+)$/.exec(line.trim());
    const rawKey = tagMatch?.[1];
    const rawValue = tagMatch?.[2];
    if (!rawKey || !rawValue) continue;
    const key = rawKey.toLowerCase();
    const value = rawValue.trim();
    if (!value) continue;
    if (key === "name") meta.name = value;
    else if (key === "version") meta.version = value;
    else if (key === "description") meta.description = value;
    else if (key === "author") meta.author = value;
  }

  return meta;
}

export function createGmStorageShim(
  extensionId: string,
  backing: Record<string, Record<string, unknown>>,
) {
  const ensureBucket = () => {
    backing[extensionId] ??= {};
    return backing[extensionId];
  };

  return {
    GM_getValue<T>(key: string, defaultValue: T): T {
      const bucket = backing[extensionId];
      if (!bucket || !(key in bucket)) {
        return defaultValue;
      }
      return bucket[key] as T;
    },
    GM_setValue(key: string, value: unknown): void {
      ensureBucket()[key] = value;
    },
    GM_deleteValue(key: string): void {
      const bucket = backing[extensionId];
      if (bucket) {
        delete bucket[key];
      }
    },
  };
}

export function applyGmStyle(styleId: string, cssText: string): void {
  if (typeof document === "undefined") return;
  const selector = `style[data-alolite-ext="${styleId}"]`;
  let styleEl = document.head.querySelector<HTMLStyleElement>(selector);
  if (!styleEl) {
    styleEl = document.createElement("style");
    styleEl.setAttribute("data-alolite-ext", styleId);
    document.head.appendChild(styleEl);
  }
  styleEl.textContent = cssText;
}

export function removeGmStyle(styleId: string): void {
  if (typeof document === "undefined") return;
  const existing = document.head.querySelector(`style[data-alolite-ext="${styleId}"]`);
  existing?.remove();
}

export function syncEnabledCssStyles(items: readonly ExtensionItem[]): void {
  if (typeof document === "undefined") return;
  const activeCssIds = new Set<string>();
  for (const item of items) {
    if (item.kind === "css" && item.enabled) {
      activeCssIds.add(item.id);
      applyGmStyle(item.id, item.source);
    }
  }
  const existingStyles = document.head.querySelectorAll("style[data-alolite-ext]");
  for (const el of existingStyles) {
    const id = el.getAttribute("data-alolite-ext");
    if (id && !activeCssIds.has(id)) {
      el.remove();
    }
  }
}

export function toggleExtensionItem(
  items: readonly ExtensionItem[],
  id: string,
  enabled: boolean,
): ExtensionItem[] {
  return items.map((item) => (item.id === id ? { ...item, enabled } : item));
}

export function removeExtensionItem(items: readonly ExtensionItem[], id: string): ExtensionItem[] {
  return items.filter((item) => item.id !== id);
}

export function loadExtensions(): ExtensionItem[] {
  try {
    if (typeof window === "undefined") return [];
    const raw = window.localStorage.getItem(EXTENSIONS_STORAGE_KEY);
    if (!raw) return [];
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return parsed.filter(
      (item): item is ExtensionItem =>
        Boolean(item) &&
        typeof item === "object" &&
        typeof (item as ExtensionItem).id === "string" &&
        typeof (item as ExtensionItem).source === "string",
    );
  } catch {
    return [];
  }
}

export function saveExtensions(items: readonly ExtensionItem[]): void {
  try {
    if (typeof window !== "undefined") {
      window.localStorage.setItem(EXTENSIONS_STORAGE_KEY, JSON.stringify(items));
    }
  } catch {
    // Ignore storage quota or sandbox errors; caller retains in-memory state.
  }
}

export function loadGmValuesStore(): Record<string, Record<string, unknown>> {
  try {
    if (typeof window === "undefined") return {};
    const raw = window.localStorage.getItem(GM_VALUES_STORAGE_KEY);
    if (!raw) return {};
    const parsed: unknown = JSON.parse(raw);
    return parsed && typeof parsed === "object"
      ? (parsed as Record<string, Record<string, unknown>>)
      : {};
  } catch {
    return {};
  }
}

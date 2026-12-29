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

const FORBIDDEN_KEYS = new Set(["__proto__", "constructor", "prototype"]);
const EXTERNAL_CSS_URL_RE = /(?:@import\b|url\(\s*['"]?\s*https?:)/i;

export function hasUnsafeExternalCssUrl(cssText: string): boolean {
  return EXTERNAL_CSS_URL_RE.test(cssText);
}

function findStyleElementByExtId(styleId: string): HTMLStyleElement | null {
  if (typeof document === "undefined") return null;
  const existing = document.head.querySelectorAll<HTMLStyleElement>("style[data-alolite-ext]");
  for (const el of existing) {
    if (el.getAttribute("data-alolite-ext") === styleId) {
      return el;
    }
  }
  return null;
}

export function createGmStorageShim(
  extensionId: string,
  backing: Record<string, Record<string, unknown>>,
) {
  if (FORBIDDEN_KEYS.has(extensionId)) {
    throw new Error("Invalid extension ID");
  }
  const ensureBucket = () => {
    if (!Object.prototype.hasOwnProperty.call(backing, extensionId)) {
      backing[extensionId] = Object.create(null) as Record<string, unknown>;
    }
    return backing[extensionId]!;
  };

  return {
    GM_getValue<T>(key: string, defaultValue: T): T {
      if (FORBIDDEN_KEYS.has(key)) return defaultValue;
      const bucket = Object.prototype.hasOwnProperty.call(backing, extensionId)
        ? backing[extensionId]
        : undefined;
      if (!bucket || !Object.prototype.hasOwnProperty.call(bucket, key)) {
        return defaultValue;
      }
      return bucket[key] as T;
    },
    GM_setValue(key: string, value: unknown): void {
      if (FORBIDDEN_KEYS.has(key)) return;
      ensureBucket()[key] = value;
    },
    GM_deleteValue(key: string): void {
      if (FORBIDDEN_KEYS.has(key)) return;
      const bucket = Object.prototype.hasOwnProperty.call(backing, extensionId)
        ? backing[extensionId]
        : undefined;
      if (bucket) {
        delete bucket[key];
      }
    },
  };
}

export function applyGmStyle(styleId: string, cssText: string): void {
  if (typeof document === "undefined") return;
  let styleEl = findStyleElementByExtId(styleId);
  if (!styleEl) {
    styleEl = document.createElement("style");
    styleEl.setAttribute("data-alolite-ext", styleId);
    document.head.appendChild(styleEl);
  }
  styleEl.textContent = cssText;
}

export function removeGmStyle(styleId: string): void {
  const existing = findStyleElementByExtId(styleId);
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

export function disableAllCssItems(items: readonly ExtensionItem[]): ExtensionItem[] {
  return items.map((item) => (item.kind === "css" ? { ...item, enabled: false } : item));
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
    return parsed.filter((item): item is ExtensionItem => {
      if (!item || typeof item !== "object") return false;
      const rec = item as Partial<ExtensionItem>;
      return (
        typeof rec.id === "string" &&
        !FORBIDDEN_KEYS.has(rec.id) &&
        (rec.kind === "css" || rec.kind === "userscript") &&
        typeof rec.fileName === "string" &&
        typeof rec.name === "string" &&
        typeof rec.version === "string" &&
        typeof rec.enabled === "boolean" &&
        typeof rec.source === "string"
      );
    });
  } catch {
    return [];
  }
}

export function saveExtensions(items: readonly ExtensionItem[]): boolean {
  try {
    if (typeof window === "undefined") return false;
    window.localStorage.setItem(EXTENSIONS_STORAGE_KEY, JSON.stringify(items));
    return true;
  } catch {
    return false;
  }
}

export function loadGmValuesStore(): Record<string, Record<string, unknown>> {
  try {
    if (typeof window === "undefined")
      return Object.create(null) as Record<string, Record<string, unknown>>;
    const raw = window.localStorage.getItem(GM_VALUES_STORAGE_KEY);
    if (!raw) return Object.create(null) as Record<string, Record<string, unknown>>;
    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
      return Object.create(null) as Record<string, Record<string, unknown>>;
    }
    const result = Object.create(null) as Record<string, Record<string, unknown>>;
    for (const [extId, bucket] of Object.entries(parsed as Record<string, unknown>)) {
      if (
        FORBIDDEN_KEYS.has(extId) ||
        !bucket ||
        typeof bucket !== "object" ||
        Array.isArray(bucket)
      ) {
        continue;
      }
      const cleanBucket = Object.create(null) as Record<string, unknown>;
      for (const [k, v] of Object.entries(bucket as Record<string, unknown>)) {
        if (FORBIDDEN_KEYS.has(k)) continue;
        cleanBucket[k] = v;
      }
      result[extId] = cleanBucket;
    }
    return result;
  } catch {
    return Object.create(null) as Record<string, Record<string, unknown>>;
  }
}

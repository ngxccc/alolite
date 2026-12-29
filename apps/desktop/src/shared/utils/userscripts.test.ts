import { describe, expect, it } from "bun:test";
import {
  classifyExtensionKind,
  createGmStorageShim,
  disableAllCssItems,
  hasUnsafeExternalCssUrl,
  parseUserscriptMetadata,
  removeExtensionItem,
  toggleExtensionItem,
} from "./userscripts";

describe("userscripts (#369)", () => {
  it("classifies allowed extension filenames and rejects unsupported types", () => {
    expect(classifyExtensionKind("theme.css")).toBe("css");
    expect(classifyExtensionKind("compact.user.js")).toBe("userscript");
    expect(classifyExtensionKind("helper.js")).toBe("userscript");
    expect(classifyExtensionKind("malware.exe")).toBeNull();
    expect(classifyExtensionKind("page.html")).toBeNull();
  });

  it("parses Tampermonkey metadata block with fallback defaults", () => {
    const script = [
      "// ==UserScript==",
      "// @name         Compact Chat",
      "// @version      2.3.1",
      "// @description  Reduces message padding",
      "// @author       AloLite Dev",
      "// ==/UserScript==",
      "console.log('hi');",
    ].join("\n");

    expect(parseUserscriptMetadata(script, "compact.user.js")).toEqual({
      name: "Compact Chat",
      version: "2.3.1",
      description: "Reduces message padding",
      author: "AloLite Dev",
    });

    expect(parseUserscriptMetadata("body { color: inherit; }", "dark-fix.css")).toEqual({
      name: "dark-fix",
      version: "1.0.0",
      description: "",
      author: "",
    });
  });

  it("isolates GM_getValue, GM_setValue, and GM_deleteValue per extension", () => {
    const backing: Record<string, Record<string, unknown>> = {};
    const shimA = createGmStorageShim("ext-a", backing);
    const shimB = createGmStorageShim("ext-b", backing);

    expect(shimA.GM_getValue("count", 0)).toBe(0);
    shimA.GM_setValue("count", 7);
    expect(shimA.GM_getValue("count", 0)).toBe(7);
    expect(shimB.GM_getValue("count", 0)).toBe(0);

    shimA.GM_deleteValue("count");
    expect(shimA.GM_getValue("count", 0)).toBe(0);
  });

  it("toggles and removes extension entries cleanly", () => {
    const items = [
      {
        id: "1",
        kind: "css" as const,
        fileName: "a.css",
        name: "Style A",
        version: "1.0.0",
        description: "",
        author: "",
        enabled: true,
        source: "",
        addedAt: 1,
      },
      {
        id: "2",
        kind: "userscript" as const,
        fileName: "b.user.js",
        name: "Script B",
        version: "1.0.0",
        description: "",
        author: "",
        enabled: false,
        source: "",
        addedAt: 2,
      },
    ];

    const toggled = toggleExtensionItem(items, "1", false);
    expect(toggled[0]?.enabled).toBe(false);
    expect(toggled[1]?.enabled).toBe(false);

    const removed = removeExtensionItem(toggled, "1");
    expect(removed.map((i) => i.id)).toEqual(["2"]);

    const disabledCss = disableAllCssItems(items);
    expect(disabledCss[0]?.enabled).toBe(false);
  });

  it("flags external URLs and @import rules in custom CSS", () => {
    expect(hasUnsafeExternalCssUrl("body { background: url('https://evil.example/x.png'); }")).toBe(
      true,
    );
    expect(hasUnsafeExternalCssUrl("@import 'https://evil.example/a.css';")).toBe(true);
    expect(hasUnsafeExternalCssUrl("body { color: var(--foreground); }")).toBe(false);
  });

  it("rejects prototype keys in GM storage shim", () => {
    const backing: Record<string, Record<string, unknown>> = {};
    expect(() => createGmStorageShim("__proto__", backing)).toThrow();
    const shim = createGmStorageShim("ext-safe", backing);
    shim.GM_setValue("constructor", "bad");
    expect(shim.GM_getValue("constructor", "fallback")).toBe("fallback");
  });
});

import { describe, expect, it } from "bun:test";
import {
  evaluateCrossFeatureImports,
  evaluateDeepLinkActionContract,
  evaluateFrontendLayerInversions,
  evaluateIpcStrictDispatch,
  evaluateNoCoarseStoreSelector,
  evaluateNoDeadIpcCatch,
  evaluateStoreImportCycles,
  evaluateWorkspaceManifests,
  extractNonStrictIpcMethods,
  evaluateGroupThreadIdLookup,
  evaluateNoDirectIpcInFeatures,
  evaluateNoRadixAsChild,
  evaluateFrontendErrorCodeUsage,
  evaluateNoHandrolledTypingDots,
  evaluateNoImmerBulkThreadUpdate,
  evaluateNoRawUiEmojis,
  evaluateNoShadowedGeneratedTypes,
  evaluateSessionResetStoreCoverage,
} from "./frontend-hygiene.ts";

describe("frontend hygiene guardrails", () => {
  it("catches cross-feature component imports while allowing same-feature imports", () => {
    const bad =
      'import { startIncomingRingtone } from "@/features/call/components/incoming-call-modal";';
    const good = 'import { startIncomingRingtone } from "@/shared/lib/ringtone";';
    const same = 'import { SettingCard } from "@/features/settings/components/primitives";';

    expect(evaluateCrossFeatureImports("call-tab.tsx", bad, "settings").length).toBe(1);
    expect(evaluateCrossFeatureImports("call-tab.tsx", good, "settings").length).toBe(0);
    expect(evaluateCrossFeatureImports("call-tab.tsx", same, "settings").length).toBe(0);
  });

  it("catches duplicate devDependencies and stale desktop lockfiles", () => {
    const rootPkg = JSON.stringify({ devDependencies: { oxlint: "^1.93.0", oxfmt: "^0.78.0" } });
    const desktopPkg = JSON.stringify({ devDependencies: { oxlint: "^1.93.0", vite: "^8.3.7" } });

    const hits = evaluateWorkspaceManifests(rootPkg, desktopPkg, true);
    expect(hits.length).toBe(2);
    expect(hits.some((h) => h.location === "apps/desktop/bun.lock")).toBe(true);
    expect(hits.some((h) => h.message.includes("oxlint"))).toBe(true);
  });

  it("catches swallowed dispatch() on strict CoreCommand wrappers including deleteThread and lookupPhone", () => {
    const brokenIpc = `
      pinThread: (id: string, g: boolean, pin: boolean) => dispatch({ type: "PinThread" }),
      muteThread: () => dispatchStrict({ type: "MuteThread" }),
      hideThread: () => dispatchStrict({ type: "HideThread" }),
      setHiddenChatPin: () => dispatchStrict({ type: "SetHiddenChatPin" }),
      resetHiddenChatPin: () => dispatchStrict({ type: "ResetHiddenChatPin" }),
      verifyHiddenChatPin: () => dispatchStrict({ type: "VerifyHiddenChatPin" }),
      deleteThread: () => dispatch({ type: "DeleteThread" }),
      lookupPhone: () => dispatchToast({ type: "LookupPhone" }),
      setContactAlias: () => dispatchStrict({ type: "SetContactAlias" }),
      saveAutoreplyRules: () => dispatchStrict({ type: "SaveAutoreplyRules" }),
      forwardMessage: () => dispatchStrict({ type: "ForwardMessage" }),
      deleteForMe: () => dispatchStrict({ type: "DeleteForMe" }),
      deleteMessage: () => dispatchStrict({ type: "DeleteMessage" }),
      downloadFile: () => dispatchStrict({ type: "DownloadFile" }),
      startCall: () => dispatchStrict({ type: "StartCall" }),
      startCallMicTest: () => dispatchStrict({ type: "StartCallMicTest" }),
      stopCallMicTest: () => dispatchStrict({ type: "StopCallMicTest" }),
      setCallDevices: () => dispatchStrict({ type: "SetCallDevices" }),
      setCallAudioConfig: () => dispatchStrict({ type: "SetCallAudioConfig" }),
    `;
    const hits = evaluateIpcStrictDispatch("ipc.ts", brokenIpc);
    expect(hits.length).toBe(3);
    expect(hits.some((h) => h.message.includes("pinThread"))).toBe(true);
    expect(hits.some((h) => h.message.includes("deleteThread"))).toBe(true);
    expect(hits.some((h) => h.message.includes("lookupPhone"))).toBe(true);
  });

  it("forbids attaching .catch() to non-strict dispatch()/dispatchToast() IPC wrappers", () => {
    const ipcSource = `
      export const ipc = {
        sendMessage: (id: string, text: string) => dispatch({ type: "SendMessage" }),
        logout: () => dispatchToast({ type: "Logout" }),
        deleteThread: (id: string) => dispatchStrict({ type: "DeleteThread" }),
      };
    `;
    const nonStrict = extractNonStrictIpcMethods(ipcSource);
    expect(nonStrict.has("sendMessage")).toBe(true);
    expect(nonStrict.has("logout")).toBe(true);
    expect(nonStrict.has("deleteThread")).toBe(false);

    const callerCode = `
      export function sendMessage(id: string, text: string) {
        return getIpcClient().sendMessage(id, text);
      }
      void sendMessage("1", "hi").catch((err) => console.error(err));
      void logout()
        .then(() => undefined)
        .catch(() => undefined);
      void deleteThread("1").catch(() => undefined);
    `;
    const hits = evaluateNoDeadIpcCatch("caller.ts", callerCode, nonStrict);
    expect(hits.length).toBe(2);
    expect(hits[0]?.rule).toBe("no-dead-ipc-catch");
    expect(hits[0]?.message).toContain("sendMessage");
    expect(hits[1]?.message).toContain("logout");
  });

  it("forbids try/catch blocks whose only awaited calls are non-strict IPC wrappers", () => {
    const ipcSource = `
      export const ipc = {
        sendMessage: (id: string, text: string) => dispatch({ type: "SendMessage" }),
        deleteForMe: (id: string) => dispatchStrict({ type: "DeleteForMe" }),
      };
    `;
    const nonStrict = extractNonStrictIpcMethods(ipcSource);
    const callerCode = `
      async function run() {
        try {
          await sendMessage("1", "hi");
        } catch {
          failed += 1;
        }
        try {
          await deleteForMe("1");
        } catch {
          failed += 1;
        }
      }
    `;
    const hits = evaluateNoDeadIpcCatch("batch.tsx", callerCode, nonStrict);
    expect(hits.length).toBe(1);
    expect(hits[0]?.rule).toBe("no-dead-ipc-catch");
    expect(hits[0]?.message).toContain("sendMessage");
  });

  it("verifies DeepLinkAction variants and fields match between deep_link.rs and ipc.ts", () => {
    const rustSource = `
      #[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
      #[serde(tag = "kind", rename_all = "snake_case")]
      pub enum DeepLinkAction {
          FocusOnly,
          OpenThread { thread_id: String, is_group: bool },
          LookupPhone { phone: String },
          Unsupported { raw_url: String, reason: String },
      }
    `;
    const matchingTs = `
      export type DeepLinkAction =
        | { kind: "focus_only" }
        | { kind: "open_thread"; thread_id: string; is_group: boolean }
        | { kind: "lookup_phone"; phone: string }
        | { kind: "unsupported"; raw_url: string; reason: string };
    `;
    expect(
      evaluateDeepLinkActionContract("deep_link.rs", rustSource, "ipc.ts", matchingTs).length,
    ).toBe(0);

    const driftedTs = `
      export type DeepLinkAction =
        | { kind: "focus_only" }
        | { kind: "open_thread"; thread_id: string }
        | { kind: "extra_variant"; foo: string };
    `;
    const hits = evaluateDeepLinkActionContract("deep_link.rs", rustSource, "ipc.ts", driftedTs);
    expect(hits.length).toBe(4);
    expect(hits.some((h) => h.message.includes("open_thread"))).toBe(true);
    expect(hits.some((h) => h.message.includes("lookup_phone"))).toBe(true);
    expect(hits.some((h) => h.message.includes("unsupported"))).toBe(true);
    expect(hits.some((h) => h.message.includes("extra_variant"))).toBe(true);
  });
});

describe("extractNonStrictIpcMethods (multiline params)", () => {
  it("ignores indented multiline parameter types and extracts only top-level non-strict methods", () => {
    const sample = `
export const ipc = {
  sendQuote: (
    threadId: string,
    isGroup: boolean,
    caption: string,
  ) => dispatch({ type: "SendQuote", payload: { threadId, isGroup, caption } }),
  deleteThread: (
    threadId: string,
    isGroup: boolean,
  ) => dispatchStrict({ type: "DeleteThread", payload: { threadId, isGroup } }),
  sendTyping: (threadId: string) => dispatchToast({ type: "SendTyping", payload: { threadId } }),
};
`;
    const methods = extractNonStrictIpcMethods(sample);
    expect(methods.has("sendQuote")).toBe(true);
    expect(methods.has("sendTyping")).toBe(true);
    expect(methods.has("deleteThread")).toBe(false);
    expect(methods.has("isGroup")).toBe(false);
    expect(methods.has("caption")).toBe(false);
  });
});

describe("evaluateNoCoarseStoreSelector", () => {
  it("flags whole-map mediaCache subscriptions and bare whole-store calls", () => {
    const bad = `
      const mediaCache = useMediaCacheStore((s) => s.mediaCache);
      const multi = useMediaCacheStore(
        (state) => state.mediaCache,
      );
      const chat = useChatStore();
      const ui = useUIStore(  );
      const auth = useAuthStore();
      const picker = usePickerCatalogStore();
    `;
    const hits = evaluateNoCoarseStoreSelector("apps/desktop/src/features/chat/bad.tsx", bad);
    expect(hits.length).toBe(6);
    expect(hits.every((h) => h.rule === "no-coarse-store-selector")).toBe(true);
    expect(hits[0]?.message).toContain("useMediaUrl");
    expect(hits[1]?.message).toContain("useMediaUrl");
    expect(hits[2]?.message).toContain("useChatStore()");
    expect(hits[3]?.message).toContain("useUIStore()");
    expect(hits[4]?.message).toContain("useAuthStore()");
    expect(hits[5]?.message).toContain("usePickerCatalogStore()");
  });

  it("allows key-indexed mediaCache selectors, non-mediaCache slices, getState(), and comments", () => {
    const good = `
      // useMediaCacheStore((s) => s.mediaCache)
      /* useChatStore() */
      const url = useMediaCacheStore((s) => (key ? s.mediaCache[key] : undefined));
      const direct = useMediaCacheStore((s) => s.mediaCache[id]);
      const optional = useMediaCacheStore((s) => s.mediaCache?.[id]);
      const links = useMediaCacheStore((s) => s.linkMetadataCache);
      const snapshot = useMediaCacheStore.getState().mediaCache;
      const selected = useChatStore((s) => (s.selectedThreadId ? s.threadsById[s.selectedThreadId] : undefined));
    `;
    const hits = evaluateNoCoarseStoreSelector("apps/desktop/src/features/chat/good.tsx", good);
    expect(hits).toEqual([]);
  });
});

describe("evaluateCrossFeatureImports (broadened)", () => {
  it("catches cross-feature utility, hook, and root imports while allowing same-feature imports", () => {
    const badUtil = 'import { isPhotoMessage } from "@/features/chat/utils/messages";';
    const badRoot = 'import { foo } from "@/features/chat";';
    const sameUtil = 'import { isThreadMuted } from "@/features/threads/utils/mute-presets";';
    const sharedDomain = 'import { isPhotoMessage } from "@/shared/domain/messages";';
    const commented = '// import { isPhotoMessage } from "@/features/chat/utils/messages";';

    expect(evaluateCrossFeatureImports("info-drawer.tsx", badUtil, "threads").length).toBe(1);
    expect(evaluateCrossFeatureImports("info-drawer.tsx", badRoot, "threads").length).toBe(1);
    expect(evaluateCrossFeatureImports("info-drawer.tsx", sameUtil, "threads").length).toBe(0);
    expect(evaluateCrossFeatureImports("info-drawer.tsx", sharedDomain, "threads").length).toBe(0);
    expect(evaluateCrossFeatureImports("info-drawer.tsx", commented, "threads").length).toBe(0);
  });
});

describe("evaluateFrontendLayerInversions", () => {
  it("flags @/features/ imports inside shared/ and stores/ while ignoring comments and @/shared/", () => {
    const bad = `
      import { isNearBottom } from "@/features/chat/utils/scroll";
      import { sortThreads } from "@/features/threads/utils/threads";
    `;
    const good = `
      // import { sortThreads } from "@/features/threads/utils/threads";
      import { isNearBottom } from "@/shared/domain/scroll";
      import { sortThreads } from "@/shared/domain/threads";
    `;

    const hits = evaluateFrontendLayerInversions("apps/desktop/src/stores/use-chat-store.ts", bad);
    expect(hits.length).toBe(2);
    expect(hits.every((h) => h.rule === "no-layer-inversion")).toBe(true);
    expect(
      evaluateFrontendLayerInversions("apps/desktop/src/shared/ui/chat/list.tsx", good),
    ).toEqual([]);
  });
});

describe("evaluateStoreImportCycles", () => {
  it("passes on an acyclic store DAG including shared leaf dependencies", () => {
    const dag = new Map<string, string>([
      ["apps/desktop/src/stores/use-ui-store.ts", 'import { create } from "zustand";'],
      ["apps/desktop/src/stores/use-chat-store.ts", 'import { create } from "zustand";'],
      [
        "apps/desktop/src/stores/use-settings-store.ts",
        `
          import { useChatStore } from "./use-chat-store";
          import { useUIStore } from "./use-ui-store";
        `,
      ],
      [
        "apps/desktop/src/stores/use-call-store.ts",
        `
          import { useSettingsStore } from "./use-settings-store";
          import { useUIStore } from "@/stores/use-ui-store";
        `,
      ],
    ]);

    expect(evaluateStoreImportCycles(dag)).toEqual([]);
  });

  it("detects 3-way circular store imports across relative and @/stores/ specifiers", () => {
    const cyclic = new Map<string, string>([
      [
        "apps/desktop/src/stores/use-ui-store.ts",
        'import { useChatStore } from "./use-chat-store";',
      ],
      [
        "apps/desktop/src/stores/use-chat-store.ts",
        'import { useSettingsStore } from "@/stores/use-settings-store";',
      ],
      [
        "apps/desktop/src/stores/use-settings-store.ts",
        'import { useUIStore } from "./use-ui-store";',
      ],
    ]);

    const hits = evaluateStoreImportCycles(cyclic);
    expect(hits.length).toBe(1);
    expect(hits[0]?.rule).toBe("no-store-import-cycle");
    expect(hits[0]?.message).toContain("use-chat-store");
    expect(hits[0]?.message).toContain("use-settings-store");
    expect(hits[0]?.message).toContain("use-ui-store");
  });

  it("detects 2-way cycles and ignores commented-out imports", () => {
    const twoWay = new Map<string, string>([
      ["apps/desktop/src/stores/use-a-store.ts", 'import { useBStore } from "./use-b-store";'],
      ["apps/desktop/src/stores/use-b-store.ts", 'import { useAStore } from "./use-a-store";'],
    ]);
    const hits = evaluateStoreImportCycles(twoWay);
    expect(hits.length).toBe(1);
    expect(hits[0]?.rule).toBe("no-store-import-cycle");

    const commentedOnly = new Map<string, string>([
      ["apps/desktop/src/stores/use-a-store.ts", '// import { useBStore } from "./use-b-store";'],
      ["apps/desktop/src/stores/use-b-store.ts", 'import { useAStore } from "./use-a-store";'],
    ]);
    expect(evaluateStoreImportCycles(commentedOnly)).toEqual([]);
  });
});

describe("poll-retro frontend guardrails", () => {
  it("evaluateGroupThreadIdLookup flags ad-hoc group_ prefix stripping outside shared/domain/threads.ts", () => {
    const bad = [
      'const bare = poll.group_id.replace(/^group_/, "");',
      "const target = chat.threadsById[`group_${bare}`];",
    ].join("\n");
    const hits = evaluateGroupThreadIdLookup("apps/desktop/src/stores/core-event-router.ts", bad);
    expect(hits).toHaveLength(2);
    expect(hits[0]?.rule).toBe("group-thread-id-ssot");

    expect(
      evaluateGroupThreadIdLookup(
        "apps/desktop/src/stores/core-event-router.ts",
        "const target = resolveGroupThread(chat.threadsById, poll.group_id);",
      ),
    ).toEqual([]);
    expect(evaluateGroupThreadIdLookup("apps/desktop/src/shared/domain/threads.ts", bad)).toEqual(
      [],
    );
  });

  it("evaluateSessionResetStoreCoverage flags stores omitted from session-reset.ts", () => {
    const resetSrc = 'import { useChatStore } from "./use-chat-store";\n';
    const hits = evaluateSessionResetStoreCoverage(
      ["use-auth-store.ts", "use-chat-store.ts", "use-poll-store.ts"],
      resetSrc,
    );
    expect(hits).toHaveLength(1);
    expect(hits[0]?.rule).toBe("session-reset-store-coverage");
    expect(hits[0]?.location).toBe("apps/desktop/src/stores/use-poll-store.ts");

    expect(
      evaluateSessionResetStoreCoverage(
        ["use-auth-store.ts", "use-chat-store.ts", "use-poll-store.ts"],
        `${resetSrc}import { usePollStore } from "./use-poll-store";\n`,
      ),
    ).toEqual([]);
  });

  it("evaluateNoDirectIpcInFeatures flags raw @tauri-apps/api/core and raw ipc singleton in features/ while allowing getIpcClient()", () => {
    const badRawTauri = 'import { invoke } from "@tauri-apps/api/core";\n';
    const badSingleton = 'import { ipc } from "@/shared/api/ipc";\n';
    const hitsTauri = evaluateNoDirectIpcInFeatures(
      "apps/desktop/src/features/chat/components/poll-card.tsx",
      badRawTauri,
    );
    expect(hitsTauri).toHaveLength(1);
    expect(hitsTauri[0]?.rule).toBe("no-direct-ipc-in-features");

    const hitsSingleton = evaluateNoDirectIpcInFeatures(
      "apps/desktop/src/features/chat/components/poll-card.tsx",
      badSingleton,
    );
    expect(hitsSingleton).toHaveLength(1);
    expect(hitsSingleton[0]?.rule).toBe("no-direct-ipc-in-features");

    expect(
      evaluateNoDirectIpcInFeatures(
        "apps/desktop/src/features/chat/components/poll-card.tsx",
        'import { formatIpcError, getIpcClient } from "@/shared/api/ipc";\n',
      ),
    ).toEqual([]);
  });

  it("evaluateNoRadixAsChild flags Radix imports and asChild props while allowing Base UI render", () => {
    const bad = [
      'import * as Dialog from "@radix-ui/react-dialog";',
      "<DialogTrigger asChild><Button /></DialogTrigger>",
    ].join("\n");
    const hits = evaluateNoRadixAsChild(
      "apps/desktop/src/features/chat/components/poll-card.tsx",
      bad,
    );
    expect(hits).toHaveLength(2);
    expect(hits.every((h) => h.rule === "no-radix-as-child")).toBe(true);

    expect(
      evaluateNoRadixAsChild(
        "apps/desktop/src/features/chat/components/poll-card.tsx",
        "<TooltipTrigger render={<Button />} />",
      ),
    ).toEqual([]);
  });

  it("evaluateNoRawUiEmojis flags raw emojis in JSX text while ignoring sendMessage payload strings", () => {
    const bad = "<span>📊 Bình chọn</span>\n";
    const hits = evaluateNoRawUiEmojis(
      "apps/desktop/src/features/chat/components/poll-card.tsx",
      bad,
    );
    expect(hits).toHaveLength(1);
    expect(hits[0]?.rule).toBe("no-raw-ui-emojis");

    const ok = [
      'onClick={() => void sendMessage(thread.id, "👍", thread.is_group)}',
      '<span><BarChart3 aria-hidden="true" /> Bình chọn</span>',
    ].join("\n");
    expect(
      evaluateNoRawUiEmojis("apps/desktop/src/features/chat/components/composer.tsx", ok),
    ).toEqual([]);
  });

  it("evaluateFrontendErrorCodeUsage flags regex stripping of server error text", () => {
    const bad = 'const stripped = raw.replace(/^server error -?\\d+:\\s*/i, "").trim();\n';
    const hits = evaluateFrontendErrorCodeUsage("apps/desktop/src/shared/api/ipc.ts", bad);
    expect(hits).toHaveLength(1);
    expect(hits[0]?.rule).toBe("frontend-error-code-usage");

    expect(
      evaluateFrontendErrorCodeUsage(
        "apps/desktop/src/shared/api/ipc.ts",
        "return VI_CORE_ERRORS[record.code];\n",
      ),
    ).toEqual([]);
  });

  it("evaluateNoShadowedGeneratedTypes flags re-declared generated types outside ipc.generated.ts", () => {
    const generated = new Set(["PhoneSyncStage", "CoreErrorCode"]);
    const bad = 'export type PhoneSyncStage = "failed";\n';
    const hits = evaluateNoShadowedGeneratedTypes(
      "apps/desktop/src/shared/i18n/vi.ts",
      bad,
      generated,
    );
    expect(hits).toHaveLength(1);
    expect(hits[0]?.rule).toBe("no-shadowed-generated-types");

    expect(
      evaluateNoShadowedGeneratedTypes(
        "apps/desktop/src/shared/types/ipc.generated.ts",
        bad,
        generated,
      ),
    ).toEqual([]);
  });

  it("evaluateNoImmerBulkThreadUpdate flags Immer draft callbacks in bulk thread actions", () => {
    const bad = [
      "    mergeThreadsUpdate: (updates) => {",
      "      set((draft) => {",
      "        draft.threads = nextThreads;",
      "      });",
      "    },",
    ].join("\n");
    const hits = evaluateNoImmerBulkThreadUpdate("apps/desktop/src/stores/use-chat-store.ts", bad);
    expect(hits).toHaveLength(1);
    expect(hits[0]?.rule).toBe("no-immer-bulk-thread-update");

    const ok = [
      "    mergeThreadsUpdate: (updates) => {",
      "      set({ threads: nextThreads, threadsById: nextById });",
      "    },",
    ].join("\n");
    expect(
      evaluateNoImmerBulkThreadUpdate("apps/desktop/src/stores/use-chat-store.ts", ok),
    ).toEqual([]);
  });

  it("evaluateNoHandrolledTypingDots flags raw animate-bounce in feature TSX", () => {
    const bad = '<span className="h-1.5 w-1.5 animate-bounce rounded-full bg-primary" />\n';
    const hits = evaluateNoHandrolledTypingDots(
      "apps/desktop/src/features/chat/components/chat-area.tsx",
      bad,
    );
    expect(hits).toHaveLength(1);
    expect(hits[0]?.rule).toBe("no-handrolled-typing-dots");

    expect(
      evaluateNoHandrolledTypingDots(
        "apps/desktop/src/features/chat/components/chat-area.tsx",
        "<TypingDots />\n",
      ),
    ).toEqual([]);
  });
});

describe("AST precision regressions", () => {
  it("catches chained .getState().nonStrict() inside try/catch and ignores string-literal lookalikes", () => {
    const nonStrict = new Set(["setCallDevices"]);
    const bad = [
      "async function run() {",
      "  try {",
      "    await useCallStore.getState().setCallDevices(null, null);",
      "  } catch (err) {",
      "    console.error(err);",
      "  }",
      "}",
    ].join("\n");
    const hits = evaluateNoDeadIpcCatch("apps/desktop/src/features/call/bar.tsx", bad, nonStrict);
    expect(hits).toHaveLength(1);
    expect(hits[0]?.location).toBe("apps/desktop/src/features/call/bar.tsx:3");

    const safeStrings = [
      'const note = "asChild from @radix-ui/react-dialog animate-bounce";',
      'const doc = `import { x } from "@/features/other/x";`;',
      "export function Demo() { return <div>{note + doc}</div>; }",
    ].join("\n");
    expect(
      evaluateNoRadixAsChild("apps/desktop/src/features/chat/demo.tsx", safeStrings),
    ).toHaveLength(0);
    expect(
      evaluateCrossFeatureImports("apps/desktop/src/features/chat/demo.tsx", safeStrings, "chat"),
    ).toHaveLength(0);

    // Non-call await & nested try/finally should not falsely flag dead catch; chained .then() should be caught.
    const mixedTry = [
      "async function mixed(p: Promise<void>) {",
      "  try { await setCallDevices(null, null); await p; } catch {}",
      "  try { try { await strictOp(); } finally {} await setCallDevices(null, null); } catch {}",
      "  try { await setCallDevices(null, null).then(() => {}); } catch {}",
      "}",
    ].join("\n");
    const mixedHits = evaluateNoDeadIpcCatch(
      "apps/desktop/src/features/call/m.tsx",
      mixedTry,
      nonStrict,
    );
    expect(mixedHits).toHaveLength(1);
    expect(mixedHits[0]?.location).toBe("apps/desktop/src/features/call/m.tsx:4");

    // Non-null assertion / parenthesized indexed mediaCache access is safe; import("...") type node is caught.
    expect(
      evaluateNoCoarseStoreSelector(
        "apps/desktop/src/features/chat/a.tsx",
        "const u = useMediaCacheStore((s) => s.mediaCache![k] ?? (s.mediaCache)[k]);",
      ),
    ).toHaveLength(0);
    expect(
      evaluateCrossFeatureImports(
        "apps/desktop/src/features/chat/a.ts",
        'export type X = import("@/features/threads/types").ThreadItem;',
        "chat",
      ),
    ).toHaveLength(1);
  });
});

import { describe, expect, it } from "bun:test";
import {
  evaluateCrossFeatureImports,
  evaluateDeepLinkActionContract,
  evaluateIpcStrictDispatch,
  evaluateNoCoarseStoreSelector,
  evaluateNoDeadIpcCatch,
  evaluateWorkspaceManifests,
  extractNonStrictIpcMethods,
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
      startCall: () => dispatchStrict({ type: "StartCall" }),
      startCallMicTest: () => dispatchStrict({ type: "StartCallMicTest" }),
      stopCallMicTest: () => dispatchStrict({ type: "StopCallMicTest" }),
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
    `;
    const hits = evaluateNoCoarseStoreSelector("apps/desktop/src/features/chat/bad.tsx", bad);
    expect(hits.length).toBe(5);
    expect(hits.every((h) => h.rule === "no-coarse-store-selector")).toBe(true);
    expect(hits[0]?.message).toContain("useMediaUrl");
    expect(hits[1]?.message).toContain("useMediaUrl");
    expect(hits[2]?.message).toContain("useChatStore()");
    expect(hits[3]?.message).toContain("useUIStore()");
    expect(hits[4]?.message).toContain("useAuthStore()");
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

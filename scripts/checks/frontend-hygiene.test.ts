import { describe, expect, it } from "bun:test";
import {
  evaluateCrossFeatureImports,
  evaluateIpcStrictDispatch,
  evaluateWorkspaceManifests,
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

  it("catches swallowed dispatch() on strict CoreCommand wrappers", () => {
    const brokenIpc = `
      pinThread: (id: string, g: boolean, pin: boolean) => dispatch({ type: "PinThread" }),
      muteThread: () => dispatchStrict({ type: "MuteThread" }),
      hideThread: () => dispatchStrict({ type: "HideThread" }),
      saveAutoreplyRules: () => dispatchStrict({ type: "SaveAutoreplyRules" }),
      startCall: () => dispatchStrict({ type: "StartCall" }),
      startCallMicTest: () => dispatchStrict({ type: "StartCallMicTest" }),
    `;
    const hits = evaluateIpcStrictDispatch("ipc.ts", brokenIpc);
    expect(hits.length).toBe(1);
    expect(hits[0]?.message).toContain("pinThread");
  });
});

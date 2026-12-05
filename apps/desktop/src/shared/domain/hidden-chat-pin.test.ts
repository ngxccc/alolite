import { describe, expect, it } from "bun:test";
import {
  executeHiddenChatPinAction,
  getHiddenChatPinCopy,
  type HiddenChatPinPorts,
  isValidHiddenChatPin,
} from "./hidden-chat-pin";

function makePorts(overrides: Partial<HiddenChatPinPorts> = {}): {
  ports: HiddenChatPinPorts;
  calls: string[];
} {
  const calls: string[] = [];
  const ports: HiddenChatPinPorts = {
    verifyPin: (pin) => {
      calls.push(`verify:${pin}`);
      return Promise.resolve();
    },
    setPin: (pin) => {
      calls.push(`set:${pin}`);
      return Promise.resolve();
    },
    resetPin: () => {
      calls.push("reset");
      return Promise.resolve();
    },
    ...overrides,
  };
  return { ports, calls };
}

describe("hidden-chat-pin domain controller", () => {
  it("validates 4-digit numeric PINs after trimming", () => {
    expect(isValidHiddenChatPin("1234")).toBe(true);
    expect(isValidHiddenChatPin(" 0000 ")).toBe(true);
    expect(isValidHiddenChatPin("123")).toBe(false);
    expect(isValidHiddenChatPin("12345")).toBe(false);
    expect(isValidHiddenChatPin("12ab")).toBe(false);
  });

  it("validates before invoking IPC on verify_open, verify_reveal, and verify_hide", async () => {
    for (const mode of ["verify_open", "verify_reveal", "verify_hide"] as const) {
      const { ports, calls } = makePorts();
      const bad = await executeHiddenChatPinAction(mode, { pin: "12" }, ports);
      expect(bad).toEqual({ ok: false, error: "Mã PIN phải gồm đúng 4 chữ số." });
      expect(calls).toEqual([]);

      const ok = await executeHiddenChatPinAction(mode, { pin: " 2468 " }, ports);
      expect(ok).toEqual({ ok: true });
      expect(calls).toEqual(["verify:2468"]);
    }
  });

  it("maps verify failures cleanly without leaking internal errors", async () => {
    const { ports } = makePorts({
      verifyPin: () => Promise.reject(new Error("zpw_sek internal error")),
    });
    const res = await executeHiddenChatPinAction("verify_open", { pin: "1234" }, ports);
    expect(res).toEqual({ ok: false, error: "Mã PIN không đúng." });
  });

  it("sets a new PIN in set mode and reports save failure cleanly", async () => {
    const { ports, calls } = makePorts();
    expect(await executeHiddenChatPinAction("set", { pin: "9999" }, ports)).toEqual({ ok: true });
    expect(calls).toEqual(["set:9999"]);

    const failing = makePorts({ setPin: () => Promise.reject(new Error("disk full")) });
    expect(await executeHiddenChatPinAction("set", { pin: "9999" }, failing.ports)).toEqual({
      ok: false,
      error: "Không thể lưu mã PIN.",
    });
  });

  it("verifies current PIN before saving new PIN in change mode", async () => {
    const { ports, calls } = makePorts();
    expect(
      await executeHiddenChatPinAction("change", { currentPin: "111", pin: "2222" }, ports),
    ).toEqual({ ok: false, error: "Mã PIN hiện tại phải gồm đúng 4 chữ số." });
    expect(calls).toEqual([]);

    expect(
      await executeHiddenChatPinAction("change", { currentPin: "1111", pin: "22" }, ports),
    ).toEqual({ ok: false, error: "Mã PIN mới phải gồm đúng 4 chữ số." });
    expect(calls).toEqual(["verify:1111"]);

    calls.length = 0;
    expect(
      await executeHiddenChatPinAction("change", { currentPin: "1111", pin: "2222" }, ports),
    ).toEqual({ ok: true });
    expect(calls).toEqual(["verify:1111", "set:2222"]);
  });

  it("verifies current PIN before resetting in reset mode and marks copy destructive", async () => {
    expect(getHiddenChatPinCopy("reset").destructive).toBe(true);
    expect(getHiddenChatPinCopy("reset").needsNewPin).toBe(false);

    const { ports, calls } = makePorts();
    expect(await executeHiddenChatPinAction("reset", { currentPin: "4321" }, ports)).toEqual({
      ok: true,
    });
    expect(calls).toEqual(["verify:4321", "reset"]);

    const failReset = makePorts({ resetPin: () => Promise.reject(new Error("io")) });
    expect(
      await executeHiddenChatPinAction("reset", { currentPin: "4321" }, failReset.ports),
    ).toEqual({ ok: false, error: "Không thể xoá mã PIN." });
  });
});

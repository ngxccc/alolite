import { describe, expect, it } from "bun:test";
import { formatIpcError } from "@/shared/api/ipc";
import { VI_CORE_ERRORS } from "@/shared/i18n/vi";

describe("formatIpcError", () => {
  it("preserves non-empty message on structured CoreErrorDto", () => {
    expect(formatIpcError({ code: "Network", message: "Mất kết nối máy chủ" })).toBe(
      "Mất kết nối máy chủ",
    );
  });

  it("falls back to VI_CORE_ERRORS when CoreErrorDto message is empty", () => {
    expect(formatIpcError({ code: "NotLoggedIn", message: "   " })).toBe(
      VI_CORE_ERRORS.NotLoggedIn,
    );
    expect(formatIpcError({ code: "BusinessAccountRequired" })).toBe(
      VI_CORE_ERRORS.BusinessAccountRequired,
    );
    expect(formatIpcError({ code: "RateLimited", message: "" })).toBe(VI_CORE_ERRORS.RateLimited);
  });

  it("falls back to VI_CORE_ERRORS.Internal for unrecognized plain objects", () => {
    expect(formatIpcError({})).toBe(VI_CORE_ERRORS.Internal);
    expect(formatIpcError({ code: "UnknownCode", message: "" })).toBe(VI_CORE_ERRORS.Internal);
  });

  it("handles standard Error instances and plain strings", () => {
    expect(formatIpcError(new Error("Lỗi bất ngờ"))).toBe("Lỗi bất ngờ");
    expect(formatIpcError("  Lỗi chuỗi  ")).toBe("Lỗi chuỗi");
  });
});

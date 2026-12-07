import { describe, expect, it } from "bun:test";
import { formatIpcError } from "@/shared/api/ipc";
import { VI_CORE_ERROR_REASONS, VI_CORE_ERRORS } from "@/shared/i18n/vi";

describe("formatIpcError", () => {
  it("formats typed CoreErrorReason with parameter interpolation before raw message", () => {
    expect(
      formatIpcError({
        code: "InvalidInput",
        reason: "product_photo_limit_exceeded",
        params: { max: "5" },
        message: "product photo limit exceeded",
      }),
    ).toBe("Danh sách ảnh sản phẩm không hợp lệ (tối đa 5 ảnh).");
    expect(
      formatIpcError({
        code: "InvalidInput",
        reason: "invalid_product_photo_size",
        params: { max_mb: "10" },
        message: "invalid product photo size",
      }),
    ).toBe("Kích thước ảnh sản phẩm không hợp lệ (rỗng hoặc vượt quá 10 MiB).");
    expect(
      formatIpcError({
        code: "InvalidInput",
        reason: "invalid_catalog_id",
        message: "invalid catalog id",
      }),
    ).toBe(VI_CORE_ERROR_REASONS.invalid_catalog_id);
  });

  it("falls back to message when reason is unknown and ignores malformed params", () => {
    expect(
      formatIpcError({
        code: "InvalidInput",
        reason: "unknown_future_reason",
        message: "Lỗi cụ thể từ server",
      }),
    ).toBe("Lỗi cụ thể từ server");
    expect(
      formatIpcError({
        code: "InvalidInput",
        reason: "invalid_catalog_id",
        params: ["not-a-record"],
        message: "invalid catalog id",
      }),
    ).toBe(VI_CORE_ERROR_REASONS.invalid_catalog_id);
  });

  it("preserves non-empty message on structured CoreErrorDto without reason", () => {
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

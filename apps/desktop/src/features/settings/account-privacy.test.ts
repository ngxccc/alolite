import { describe, expect, it } from "bun:test";
import {
  ALLOW_CALL_OPTIONS,
  ALLOW_MESSAGE_OPTIONS,
  BIRTHDAY_OPTIONS,
  formatTwoFactorOtpPrompt,
  labelToAllowStrangerCallCode,
  labelToAllowStrangerMessage,
  labelToBirthdayCode,
  normalizeSelectValue,
  validateTwoFactorOtp,
} from "./account-privacy";

describe("account-privacy helpers", () => {
  it("maps Vietnamese privacy labels to Zalo numeric wire codes", () => {
    expect(labelToBirthdayCode("Không hiện")).toBe(0);
    expect(labelToBirthdayCode("Hiện đầy đủ ngày, tháng, năm")).toBe(1);
    expect(labelToBirthdayCode("Chỉ hiện ngày, tháng")).toBe(2);
    expect(labelToBirthdayCode("unknown")).toBe(0);

    expect(labelToAllowStrangerMessage("Tất cả mọi người")).toBe(true);
    expect(labelToAllowStrangerMessage("Chỉ bạn bè")).toBe(false);

    expect(labelToAllowStrangerCallCode("Chỉ bạn bè")).toBe(0);
    expect(labelToAllowStrangerCallCode("Bạn bè và người lạ từng liên hệ")).toBe(1);
    expect(labelToAllowStrangerCallCode("Tất cả mọi người")).toBe(2);
  });

  it("normalizes unknown select values to the first supported option", () => {
    expect(normalizeSelectValue("Chỉ hiện ngày, tháng", BIRTHDAY_OPTIONS)).toBe(
      "Chỉ hiện ngày, tháng",
    );
    expect(normalizeSelectValue("legacy", BIRTHDAY_OPTIONS)).toBe("Không hiện");
    expect(normalizeSelectValue("all", ALLOW_MESSAGE_OPTIONS)).toBe("Tất cả mọi người");
    expect(normalizeSelectValue("all", ALLOW_CALL_OPTIONS)).toBe("Chỉ bạn bè");
  });

  it("validates 2FA OTP codes strictly", () => {
    expect(validateTwoFactorOtp(" 123456 ")).toEqual({ ok: true, code: "123456" });
    expect(validateTwoFactorOtp("1234")).toEqual({ ok: true, code: "1234" });
    expect(validateTwoFactorOtp("")).toEqual({
      ok: false,
      error: "Vui lòng nhập mã OTP.",
    });
    expect(validateTwoFactorOtp("12a456")).toEqual({
      ok: false,
      error: "Mã OTP phải gồm từ 4 đến 8 chữ số.",
    });
    expect(validateTwoFactorOtp("123")).toEqual({
      ok: false,
      error: "Mã OTP phải gồm từ 4 đến 8 chữ số.",
    });
  });

  it("formats 2FA OTP prompts with server message or masked target fallback", () => {
    expect(formatTwoFactorOtpPrompt(true, "***8899", "Mã đã gửi qua SMS")).toBe(
      "Mã đã gửi qua SMS",
    );
    expect(formatTwoFactorOtpPrompt(true, "***8899", null)).toBe(
      "Nhập mã OTP được gửi tới ***8899 để bật bảo mật hai lớp (2FA).",
    );
    expect(formatTwoFactorOtpPrompt(false, null, null)).toBe(
      "Nhập mã OTP xác thực để tắt bảo mật hai lớp (2FA).",
    );
  });
});

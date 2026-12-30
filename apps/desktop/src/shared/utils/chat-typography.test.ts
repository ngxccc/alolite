import { describe, expect, it } from "bun:test";
import {
  CHAT_FONT_SIZE_DEFAULT_PX,
  CHAT_FONT_SIZE_MAX_PX,
  CHAT_FONT_SIZE_MIN_PX,
} from "./chat-typography.constants";
import {
  clampChatFontSizePx,
  isTranslatableMessageText,
  resolveFontFamilyCss,
} from "./chat-typography";

describe("chat-typography (#339)", () => {
  it("clamps chat font sizes safely to [12, 22] px", () => {
    expect(clampChatFontSizePx(8)).toBe(CHAT_FONT_SIZE_MIN_PX);
    expect(clampChatFontSizePx(40)).toBe(CHAT_FONT_SIZE_MAX_PX);
    expect(clampChatFontSizePx(15.6)).toBe(16);
    expect(clampChatFontSizePx("bad")).toBe(CHAT_FONT_SIZE_DEFAULT_PX);
  });

  it("resolves font family CSS with safe default fallback", () => {
    expect(resolveFontFamilyCss("mono")).toContain("monospace");
    expect(resolveFontFamilyCss("unknown")).toContain("Inter");
  });

  it("filters out empty, URL-only, and symbol-only messages from translation", () => {
    expect(isTranslatableMessageText("Xin chào bạn")).toBe(true);
    expect(isTranslatableMessageText("Hello world")).toBe(true);
    expect(isTranslatableMessageText("")).toBe(false);
    expect(isTranslatableMessageText("   ")).toBe(false);
    expect(isTranslatableMessageText("123456 !!!")).toBe(false);
    expect(isTranslatableMessageText("https://example.com/page")).toBe(false);
  });
});

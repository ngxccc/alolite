import { describe, expect, it } from "bun:test";
import { matchStickerSuggestKeyword, normalizeStickerKeyword } from "./sticker-suggest";
import { foldVnSearch } from "@/shared/utils/text";

describe("sticker-suggest", () => {
  const keywordSet = new Set(["xin chào", "xin chao", "cảm ơn", "cam on", "haha", "đói"]);

  it("normalizes whitespace, nbsp, and casing", () => {
    expect(normalizeStickerKeyword("  Xin\u00a0\u00a0Chào  ")).toBe("xin chào");
  });

  it("strips Vietnamese diacritics including đ/Đ", () => {
    expect(foldVnSearch("đói quá Đêm nay")).toBe("doi qua dem nay");
  });

  it("matches accented keyword first and falls back to diacritic-stripped form", () => {
    expect(matchStickerSuggestKeyword("  Xin Chào  ", keywordSet, 4)).toBe("xin chào");
    expect(matchStickerSuggestKeyword("Cảm ơn", keywordSet, 4)).toBe("cảm ơn");
    expect(matchStickerSuggestKeyword("cam on", keywordSet, 4)).toBe("cam on");
    expect(matchStickerSuggestKeyword("ĐÓI", keywordSet, 4)).toBe("đói");
  });

  it("rejects empty, hashtag, multiline, URL, exceeding maxWords, and non-matching text", () => {
    expect(matchStickerSuggestKeyword("", keywordSet, 4)).toBeNull();
    expect(matchStickerSuggestKeyword("#haha", keywordSet, 4)).toBeNull();
    expect(matchStickerSuggestKeyword("haha\nline2", keywordSet, 4)).toBeNull();
    expect(matchStickerSuggestKeyword("https://example.com", keywordSet, 4)).toBeNull();
    expect(matchStickerSuggestKeyword("xin chào bạn rất nhiều", keywordSet, 4)).toBeNull();
    expect(matchStickerSuggestKeyword("không có trong danh sách", keywordSet, 4)).toBeNull();
    expect(matchStickerSuggestKeyword("haha", new Set(), 4)).toBeNull();
  });
});

import { describe, expect, it } from "bun:test";
import { buildSearchSnippet, findVnMatchRanges, scoreVnMatch } from "./text";

describe("Vietnamese search matching and highlighting", () => {
  it("finds diacritic-insensitive match ranges with emoji-safe UTF-16 offsets", () => {
    const text = "Gia Đình ❤️ Thành viên: Anh Huy";
    const ranges = findVnMatchRanges(text, "huy");
    expect(ranges).toHaveLength(1);
    const [start, end] = ranges[0] ?? [0, 0];
    expect(text.slice(start, end)).toBe("Huy");
  });

  it("scores prefix > word boundary > substring", () => {
    expect(scoreVnMatch("Huy Nguyễn", "huy")).toBe(3);
    expect(scoreVnMatch("Anh Huy", "huy")).toBe(2);
    expect(scoreVnMatch("NgọcHuy", "huy")).toBe(1);
    expect(scoreVnMatch("Tuấn Minh", "huy")).toBe(0);
  });

  it("builds centered search snippets when the match appears deep in a long message", () => {
    const text = "Đây là một đoạn văn bản rất dài nằm ở phía trước từ khóa cần tìm trong tin nhắn";
    const snippet = buildSearchSnippet(text, "tu khoa", 10);
    expect(snippet.startsWith("…")).toBe(true);
    expect(snippet).toContain("từ khóa");
  });
});

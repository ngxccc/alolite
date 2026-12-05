import { describe, expect, it } from "bun:test";
import { splitTextWithUrls } from "./links";

describe("splitTextWithUrls", () => {
  it("returns plain text untouched when no http/https URL is present", () => {
    expect(splitTextWithUrls("Xin chào, không có link nào")).toEqual([
      { kind: "text", text: "Xin chào, không có link nào" },
    ]);
    expect(splitTextWithUrls("javascript:alert(1)")).toEqual([
      { kind: "text", text: "javascript:alert(1)" },
    ]);
  });

  it("extracts multiple URLs and strips trailing sentence punctuation", () => {
    expect(
      splitTextWithUrls("Xem tại https://example.com/a, hoặc (https://example.org/b)."),
    ).toEqual([
      { kind: "text", text: "Xem tại " },
      { kind: "link", text: "https://example.com/a", url: "https://example.com/a" },
      { kind: "text", text: "," },
      { kind: "text", text: " hoặc (" },
      { kind: "link", text: "https://example.org/b", url: "https://example.org/b" },
      { kind: "text", text: ")." },
    ]);
  });

  it("preserves balanced parentheses inside Wikipedia-style URLs", () => {
    expect(splitTextWithUrls("https://en.wikipedia.org/wiki/Rust_(programming_language).")).toEqual(
      [
        {
          kind: "link",
          text: "https://en.wikipedia.org/wiki/Rust_(programming_language)",
          url: "https://en.wikipedia.org/wiki/Rust_(programming_language)",
        },
        { kind: "text", text: "." },
      ],
    );
  });
});

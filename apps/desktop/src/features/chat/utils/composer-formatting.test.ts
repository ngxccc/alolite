import { describe, expect, it } from "bun:test";
import { applyComposerFormat } from "@/features/chat/utils/composer-formatting";

describe("applyComposerFormat", () => {
  it("wraps selected text with markdown markers and preserves selection inside", () => {
    expect(applyComposerFormat("Xin chào bạn", 4, 8, "bold")).toEqual({
      text: "Xin **chào** bạn",
      selectionStart: 6,
      selectionEnd: 10,
    });

    expect(applyComposerFormat("hello", 0, 5, "strike")).toEqual({
      text: "~~hello~~",
      selectionStart: 2,
      selectionEnd: 7,
    });
  });

  it("toggles off formatting when delimiters are inside or immediately outside selection", () => {
    expect(applyComposerFormat("Xin **chào** bạn", 6, 10, "bold")).toEqual({
      text: "Xin chào bạn",
      selectionStart: 4,
      selectionEnd: 8,
    });

    expect(applyComposerFormat("Xin __chào__ bạn", 4, 12, "underline")).toEqual({
      text: "Xin chào bạn",
      selectionStart: 4,
      selectionEnd: 8,
    });
  });

  it("inserts delimiter pair and centers caret when selection is empty", () => {
    expect(applyComposerFormat("ab", 1, 1, "italic")).toEqual({
      text: "a**b",
      selectionStart: 2,
      selectionEnd: 2,
    });
  });
});

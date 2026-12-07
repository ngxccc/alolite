import { describe, expect, it } from "bun:test";
import {
  applyComposerFormat,
  clearComposerFormat,
  richTextToTiptapJson,
  serializeTiptapJson,
} from "@/features/chat/utils/composer-formatting";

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

  it("clears formatting markers from selection or full text", () => {
    expect(clearComposerFormat("Xin **chào** __bạn__", 4, 12)).toEqual({
      text: "Xin chào __bạn__",
      selectionStart: 4,
      selectionEnd: 8,
    });

    expect(clearComposerFormat("**Xin** *chào*", 2, 2)).toEqual({
      text: "Xin chào",
      selectionStart: 2,
      selectionEnd: 2,
    });
  });

  it("serializes and parses TipTap JSON without exposing markdown markers", () => {
    const doc = richTextToTiptapJson("Xin **chào** *bạn*\n__gạch__ ~~xong~~");
    expect(serializeTiptapJson(doc)).toBe("Xin **chào** *bạn*\n__gạch__ ~~xong~~");

    expect(
      serializeTiptapJson({
        type: "doc",
        content: [
          {
            type: "paragraph",
            attrs: { indent: 2 },
            content: [
              { type: "text", text: "he", marks: [{ type: "bold" }] },
              {
                type: "text",
                text: "llo",
                marks: [
                  { type: "bold" },
                  { type: "textStyle", attrs: { fontSize: "18px", color: "#0068FF" } },
                ],
              },
            ],
          },
          {
            type: "bulletList",
            content: [
              {
                type: "listItem",
                content: [{ type: "paragraph", content: [{ type: "text", text: "item" }] }],
              },
            ],
          },
        ],
      }),
    ).toBe("[ind=20]**he**[size=18][color=0068ff]**llo**[/color][/size]\n- item");
  });
});

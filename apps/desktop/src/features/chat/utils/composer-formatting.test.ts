import { describe, expect, it } from "bun:test";
import {
  richTextToTiptapJson,
  serializeTiptapJson,
} from "@/features/chat/utils/composer-formatting";

describe("composer-formatting TipTap serialization", () => {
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

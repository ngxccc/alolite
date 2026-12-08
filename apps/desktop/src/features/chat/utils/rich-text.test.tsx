import { describe, expect, it } from "bun:test";
import { renderToStaticMarkup } from "react-dom/server";
import { MessageText } from "@/features/chat/components/message-text";
import { parseRichTextNodes } from "@/features/chat/utils/rich-text";
import type { ChatMessage } from "@/shared/types/ipc.generated";

function sampleMessage(overrides: Partial<ChatMessage>): ChatMessage {
  return {
    id: "m1",
    sender: "Alice",
    sender_id: "u1",
    text: "",
    time: "10:00",
    ts: 1700000000000,
    is_outgoing: false,
    kind: "text",
    ...overrides,
  };
}

describe("parseRichTextNodes", () => {
  it("parses bold, italic, combined bold+italic, underline, strikethrough, and inline code", () => {
    expect(
      parseRichTextNodes("**đậm** *nghiêng* ***cả hai*** __gạch chân__ ~~gạch ngang~~ `mã`"),
    ).toEqual([
      { kind: "strong", children: [{ kind: "text", text: "đậm" }] },
      { kind: "text", text: " " },
      { kind: "em", children: [{ kind: "text", text: "nghiêng" }] },
      { kind: "text", text: " " },
      {
        kind: "strong",
        children: [{ kind: "em", children: [{ kind: "text", text: "cả hai" }] }],
      },
      { kind: "text", text: " " },
      { kind: "underline", children: [{ kind: "text", text: "gạch chân" }] },
      { kind: "text", text: " " },
      { kind: "strike", children: [{ kind: "text", text: "gạch ngang" }] },
      { kind: "text", text: " " },
      { kind: "code", text: "mã" },
    ]);
  });

  it("keeps underscores and asterisks inside URLs intact", () => {
    expect(parseRichTextNodes("Xem https://example.com/my_file_name.png nhé")).toEqual([
      { kind: "text", text: "Xem " },
      {
        kind: "link",
        text: "https://example.com/my_file_name.png",
        url: "https://example.com/my_file_name.png",
      },
      { kind: "text", text: " nhé" },
    ]);
  });

  it("does not italicize math expressions with spaced asterisks or unclosed markers", () => {
    expect(parseRichTextNodes("2 * 3 * 4 = 24 và *chưa đóng")).toEqual([
      { kind: "text", text: "2 * 3 * 4 = 24 và *chưa đóng" },
    ]);
  });

  it("keeps inline code literal without nested formatting or linkification", () => {
    expect(parseRichTextNodes("`**không đậm** https://a.b`")).toEqual([
      { kind: "code", text: "**không đậm** https://a.b" },
    ]);
  });

  it("strips trailing sentence punctuation while preserving balanced Wikipedia parentheses", () => {
    expect(
      parseRichTextNodes("Đọc (https://en.wikipedia.org/wiki/Rust_(programming_language))."),
    ).toEqual([
      { kind: "text", text: "Đọc (" },
      {
        kind: "link",
        text: "https://en.wikipedia.org/wiki/Rust_(programming_language)",
        url: "https://en.wikipedia.org/wiki/Rust_(programming_language)",
      },
      { kind: "text", text: ")." },
    ]);
    expect(parseRichTextNodes("javascript:alert(1)")).toEqual([
      { kind: "text", text: "javascript:alert(1)" },
    ]);
  });

  it("renders formatted URLs cleanly without leaking closing markers into href", () => {
    expect(parseRichTextNodes("**https://example.com/a_b**")).toEqual([
      {
        kind: "strong",
        children: [
          {
            kind: "link",
            text: "https://example.com/a_b",
            url: "https://example.com/a_b",
          },
        ],
      },
    ]);
  });
});

describe("MessageText rich-text rendering", () => {
  it("renders formatted tags alongside @mentions and escapes HTML", () => {
    const text = "@An **báo cáo** ~~cũ~~ __mới__ <script>x</script>";
    const html = renderToStaticMarkup(
      <MessageText
        msg={sampleMessage({
          text,
          wire_ref: {
            fields: {
              mentions: [{ uid: "u-an", pos: 0, len: 3 }],
            },
          },
        })}
      />,
    );

    expect(html).toContain('data-mention="user"');
    expect(html).toContain(">@An</span>");
    expect(html).toContain('<strong class="font-bold">báo cáo</strong>');
    expect(html).toContain('<s class="line-through">cũ</s>');
    expect(html).toContain('<u class="underline underline-offset-2">mới</u>');
    expect(html).toContain("&lt;script&gt;x&lt;/script&gt;");
    expect(html).not.toContain("<script>");
  });

  it("strips leading [Link] and media fallback prefixes while preserving mentions", () => {
    const linkHtml = renderToStaticMarkup(
      <MessageText
        msg={sampleMessage({
          text: "[Link] https://www.facebook.com/share/1Dms6THbxL/",
        })}
      />,
    );

    expect(linkHtml).not.toContain("[Link]");
    expect(linkHtml).toContain("https://www.facebook.com/share/1Dms6THbxL/");

    const mentionHtml = renderToStaticMarkup(
      <MessageText
        msg={sampleMessage({
          text: "[Link] @All cán bộ các lớp",
          wire_ref: {
            fields: {
              mentions: [{ uid: "-1", pos: 7, len: 4 }],
            },
          },
        })}
      />,
    );

    expect(mentionHtml).not.toContain("[Link]");
    expect(mentionHtml).toContain('data-mention="all"');
    expect(mentionHtml).toContain(">@All</span>");

    const photoHtml = renderToStaticMarkup(
      <MessageText
        msg={sampleMessage({
          text: "[Photo] Thông báo Cuộc thi",
        })}
      />,
    );

    expect(photoHtml).not.toContain("[Photo]");
    expect(photoHtml).toContain("Thông báo Cuộc thi");
  });
});

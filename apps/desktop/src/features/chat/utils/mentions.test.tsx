import { describe, expect, it } from "bun:test";
import { renderToStaticMarkup } from "react-dom/server";
import type { ChatMessage } from "@/shared/types/ipc.generated";
import { getMentionClassName, MessageText } from "@/features/chat/components/message-text";
import { collectThreadMentionNames, MENTION_ALL_ID, parseMessageMentions } from "./mentions";

function sampleMessage(patch: Partial<ChatMessage>): ChatMessage {
  return {
    id: "msg-0001",
    sender: "User A",
    text: "",
    time: "10:00",
    is_outgoing: false,
    ts: 1000,
    ...patch,
  };
}

describe("parseMessageMentions", () => {
  it("returns empty array for empty text", () => {
    expect(parseMessageMentions(sampleMessage({ text: "" }))).toEqual([]);
  });

  it("returns single plain text segment when no mentions exist", () => {
    expect(parseMessageMentions(sampleMessage({ text: "Chào buổi sáng mọi người" }))).toEqual([
      { kind: "text", text: "Chào buổi sáng mọi người" },
    ]);
  });

  it("parses multiple mentions from wire_ref.fields.mentions including Vietnamese diacritics and emoji UTF-16 offsets", () => {
    const text = "👋 @Nguyễn Văn A và @Trần B họp nhé";
    const firstPos = text.indexOf("@Nguyễn Văn A");
    const secondPos = text.indexOf("@Trần B");

    const segments = parseMessageMentions(
      sampleMessage({
        text,
        wire_ref: {
          fields: {
            mentions: [
              { uid: "user-1", pos: firstPos, len: "@Nguyễn Văn A".length, type: 0 },
              { uid: "user-2", pos: secondPos, len: "@Trần B".length, type: 0 },
            ],
          },
        },
      }),
    );

    expect(segments).toEqual([
      { kind: "text", text: "👋 " },
      { kind: "mention", text: "@Nguyễn Văn A", uid: "user-1", isAll: false },
      { kind: "text", text: " và " },
      { kind: "mention", text: "@Trần B", uid: "user-2", isAll: false },
      { kind: "text", text: " họp nhé" },
    ]);
  });

  it("parses JSON-encoded wire_ref.fields.mentionInfo and tolerates empty or malformed payloads", () => {
    const valid = parseMessageMentions(
      sampleMessage({
        text: "Nhờ @Minh kiểm tra PR",
        wire_ref: {
          fields: {
            mentionInfo: JSON.stringify([{ uid: 12345, pos: 4, len: 5, type: 0 }]),
          },
        },
      }),
    );

    expect(valid).toEqual([
      { kind: "text", text: "Nhờ " },
      { kind: "mention", text: "@Minh", uid: "12345", isAll: false },
      { kind: "text", text: " kiểm tra PR" },
    ]);

    const malformed = parseMessageMentions(
      sampleMessage({
        text: "Tin nhắn bình thường",
        wire_ref: {
          fields: {
            mentionInfo: "{invalid-json",
          },
        },
      }),
    );
    expect(malformed).toEqual([{ kind: "text", text: "Tin nhắn bình thường" }]);

    const empty = parseMessageMentions(
      sampleMessage({
        text: "Không có tag",
        wire_ref: {
          fields: {
            mentionInfo: "[]",
          },
        },
      }),
    );
    expect(empty).toEqual([{ kind: "text", text: "Không có tag" }]);
  });

  it("parses mentions from history_source.meta.mentionsList", () => {
    const segments = parseMessageMentions(
      sampleMessage({
        text: "@all vào họp daily",
        history_source: {
          meta: {
            mentionsList: [{ uid: MENTION_ALL_ID, pos: 0, len: 4, type: 1 }],
          },
        },
      }),
    );

    expect(segments).toEqual([
      { kind: "mention", text: "@all", uid: MENTION_ALL_ID, isAll: true },
      { kind: "text", text: " vào họp daily" },
    ]);
  });

  it("highlights standalone @all fallback without matching email addresses", () => {
    const segments = parseMessageMentions(
      sampleMessage({
        is_outgoing: true,
        text: "Chào @All! Liên hệ admin@all.vn hoặc (@all).",
      }),
    );

    expect(segments).toEqual([
      { kind: "text", text: "Chào " },
      { kind: "mention", text: "@All", uid: MENTION_ALL_ID, isAll: true },
      { kind: "text", text: "! Liên hệ admin@all.vn hoặc (" },
      { kind: "mention", text: "@all", uid: MENTION_ALL_ID, isAll: true },
      { kind: "text", text: ")." },
    ]);
  });

  it("clamps out-of-bounds lengths and drops invalid or overlapping ranges", () => {
    const text = "Hello @An and @Binh";
    const segments = parseMessageMentions(
      sampleMessage({
        text,
        wire_ref: {
          fields: {
            mentions: [
              { uid: "bad-neg", pos: -1, len: 3 },
              { uid: "bad-zero", pos: 0, len: 0 },
              { uid: "bad-oob", pos: 99, len: 5 },
              { uid: "user-1", pos: 6, len: 3 },
              { uid: "overlap", pos: 7, len: 4 },
              { uid: "user-2", pos: 14, len: 50 },
            ],
          },
        },
      }),
    );

    expect(segments).toEqual([
      { kind: "text", text: "Hello " },
      { kind: "mention", text: "@An", uid: "user-1", isAll: false },
      { kind: "text", text: " and " },
      { kind: "mention", text: "@Binh", uid: "user-2", isAll: false },
    ]);
  });
});

describe("MessageText renderer", () => {
  it("escapes HTML payloads safely to prevent XSS in both plain text and mention segments", () => {
    const text = "<img src=x onerror=alert(1)> @<script>alert(1)</script> ok";
    const pos = text.indexOf("@<script>");
    const len = "@<script>alert(1)</script>".length;

    const html = renderToStaticMarkup(
      <MessageText
        msg={sampleMessage({
          text,
          wire_ref: {
            fields: {
              mentions: [{ uid: "user-xss", pos, len }],
            },
          },
        })}
      />,
    );

    expect(html).not.toContain("<img");
    expect(html).not.toContain("<script>");
    expect(html).toContain("&lt;img src=x onerror=alert(1)&gt;");
    expect(html).toContain('data-mention="user"');
    expect(html).toContain("@&lt;script&gt;alert(1)&lt;/script&gt;");
  });

  it("applies distinct theme-compatible classes for outgoing vs incoming and @all mentions", () => {
    const incomingUser = getMentionClassName(false, false);
    const outgoingUser = getMentionClassName(true, false);
    const incomingAll = getMentionClassName(false, true);
    const outgoingAll = getMentionClassName(true, true);

    expect(incomingUser).not.toBe(outgoingUser);
    expect(incomingAll).not.toBe(outgoingAll);
    expect(incomingUser).toContain("text-primary");
    expect(incomingAll).toContain("text-primary");
    expect(incomingUser).not.toContain("bg-");
    expect(outgoingUser).not.toContain("bg-");
    expect(incomingAll).not.toContain("bg-");
    expect(outgoingAll).not.toContain("bg-");

    const html = renderToStaticMarkup(
      <MessageText
        msg={sampleMessage({
          is_outgoing: true,
          text: "@all kiểm tra nhé",
        })}
        as="span"
      />,
    );

    expect(html.startsWith("<span>")).toBe(true);
    expect(html).toContain('data-mention="all"');
  });
});

describe("thread member fallback mentions", () => {
  it("highlights cached or optimistic @member mentions using thread member names longest-first", () => {
    const segments = parseMessageMentions(
      sampleMessage({
        text: "@Nguyễn Quốc Đương nộp báo cáo chua m, hỏi @Nguyễn luôn nhé",
      }),
      ["Nguyễn Quốc Đương", "Nguyễn"],
    );

    expect(segments).toEqual([
      { kind: "mention", text: "@Nguyễn Quốc Đương", uid: undefined, isAll: false },
      { kind: "text", text: " nộp báo cáo chua m, hỏi " },
      { kind: "mention", text: "@Nguyễn", uid: undefined, isAll: false },
      { kind: "text", text: " luôn nhé" },
    ]);
  });

  it("does not match partial name prefixes or email addresses in fallback mode", () => {
    const segments = parseMessageMentions(
      sampleMessage({
        text: "Gửi @Anh và mail@An.vn nhưng tag @An nhé",
      }),
      ["An"],
    );

    expect(segments).toEqual([
      { kind: "text", text: "Gửi @Anh và mail@An.vn nhưng tag " },
      { kind: "mention", text: "@An", uid: undefined, isAll: false },
      { kind: "text", text: " nhé" },
    ]);
  });
});

it("collects unique non-numeric mention names from thread members, senders, and current user sorted longest-first", () => {
  const names = collectThreadMentionNames(
    {
      is_group: true,
      name: "Nhóm dự án",
      presentation: {
        members: [
          { id: "100001", name: "Ngọc", avatar: null },
          { id: "100002", name: "Nguyễn Quốc Đương", avatar: null },
          { id: "100003", name: "99999999", avatar: null },
        ],
      } as Parameters<typeof collectThreadMentionNames>[0]["presentation"],
      messages: [
        sampleMessage({ sender: "Duy Lam" }),
        sampleMessage({ sender: "Tôi" }),
        sampleMessage({ sender: "duy lam" }),
      ],
    },
    "Trần Văn Ngọc",
  );

  expect(names).toEqual(["Nguyễn Quốc Đương", "Trần Văn Ngọc", "Duy Lam", "Ngọc"]);
});

describe("fallback mention regex cache and fast-paths", () => {
  it("invalidates fallback matching cleanly when mentionNames change and survives >64 distinct sets", () => {
    const msg = sampleMessage({ text: "Hỏi @Lan và @Minh về tiến độ" });

    expect(parseMessageMentions(msg, ["Lan"])).toEqual([
      { kind: "text", text: "Hỏi " },
      { kind: "mention", text: "@Lan", uid: undefined, isAll: false },
      { kind: "text", text: " và @Minh về tiến độ" },
    ]);

    expect(parseMessageMentions(msg, ["Lan", "Minh"])).toEqual([
      { kind: "text", text: "Hỏi " },
      { kind: "mention", text: "@Lan", uid: undefined, isAll: false },
      { kind: "text", text: " và " },
      { kind: "mention", text: "@Minh", uid: undefined, isAll: false },
      { kind: "text", text: " về tiến độ" },
    ]);

    expect(parseMessageMentions(msg, ["Minh"])).toEqual([
      { kind: "text", text: "Hỏi @Lan và " },
      { kind: "mention", text: "@Minh", uid: undefined, isAll: false },
      { kind: "text", text: " về tiến độ" },
    ]);

    for (let i = 0; i < 80; i += 1) {
      const name = `Thành Viên ${i}`;
      const res = parseMessageMentions(sampleMessage({ text: `Chào @${name}!` }), [name]);
      expect(res).toEqual([
        { kind: "text", text: "Chào " },
        { kind: "mention", text: `@${name}`, uid: undefined, isAll: false },
        { kind: "text", text: "!" },
      ]);
    }

    expect(parseMessageMentions(msg, ["Lan"])).toEqual([
      { kind: "text", text: "Hỏi " },
      { kind: "mention", text: "@Lan", uid: undefined, isAll: false },
      { kind: "text", text: " và @Minh về tiến độ" },
    ]);
  });

  it("handles plain text without @ and mixed structured + fallback mentions consistently", () => {
    const plain = parseMessageMentions(sampleMessage({ text: "Không có ký tự tag nào" }), [
      "Nguyễn Văn A",
    ]);
    expect(plain).toEqual([{ kind: "text", text: "Không có ký tự tag nào" }]);

    const mixed = parseMessageMentions(
      sampleMessage({
        text: "@An kiểm tra cùng @all nhé",
        wire_ref: {
          fields: {
            mentions: [{ uid: "u-an", pos: 0, len: 3 }],
          },
        },
      }),
      ["An"],
    );
    expect(mixed).toEqual([
      { kind: "mention", text: "@An", uid: "u-an", isAll: false },
      { kind: "text", text: " kiểm tra cùng " },
      { kind: "mention", text: "@all", uid: "-1", isAll: true },
      { kind: "text", text: " nhé" },
    ]);
  });
});

import { describe, expect, it } from "bun:test";
import type { SidebarMember } from "@/shared/types/ipc.generated";
import { MENTION_ALL_ID } from "./mentions";
import {
  applyMentionSelection,
  buildMentionCandidates,
  findActiveMentionTrigger,
  MENTION_TYPE_ALL,
  MENTION_TYPE_USER,
  reconcilePendingMentions,
  toOutgoingMentions,
  type PendingComposerMention,
} from "./composer-mentions";

const MEMBERS: SidebarMember[] = [
  { id: "100001", name: "Nguyễn Quốc Đương", avatar: null },
  { id: "100002", name: "Duy Lam", avatar: "https://example.com/a.jpg" },
  { id: "100003", name: "Trần Văn Ngọc", avatar: null },
  { id: "100004", name: "99887766", avatar: null },
];

describe("findActiveMentionTrigger", () => {
  it("detects @ trigger at start of line and after whitespace or opening punctuation", () => {
    expect(findActiveMentionTrigger("@", 1)).toEqual({ start: 0, end: 1, query: "" });
    expect(findActiveMentionTrigger("Chào @duong", 11)).toEqual({
      start: 5,
      end: 11,
      query: "duong",
    });
    expect(findActiveMentionTrigger("(@Nguyễn Quốc", 13)).toEqual({
      start: 1,
      end: 13,
      query: "Nguyễn Quốc",
    });
  });

  it("ignores @ inside email addresses or separated by newlines", () => {
    expect(findActiveMentionTrigger("mail@gmail.com", 10)).toBeNull();
    expect(findActiveMentionTrigger("@an\nhello", 9)).toBeNull();
  });
});

describe("buildMentionCandidates", () => {
  it("pins @all first, excludes current user and numeric names, and matches Vietnamese without diacritics", () => {
    const allDefault = buildMentionCandidates(MEMBERS, "100003", "");
    expect(allDefault.map((c) => c.uid)).toEqual([MENTION_ALL_ID, "100001", "100002"]);

    const filtered = buildMentionCandidates(MEMBERS, "100003", "duong");
    expect(filtered).toEqual([
      { uid: "100001", name: "Nguyễn Quốc Đương", avatar: null, isAll: false },
    ]);

    const onlyAll = buildMentionCandidates(MEMBERS, "100003", "all");
    expect(onlyAll.map((c) => c.uid)).toEqual([MENTION_ALL_ID]);
  });
});

describe("applyMentionSelection, reconcilePendingMentions, and toOutgoingMentions", () => {
  it("inserts selected mention with trailing space and preserves UTF-16 offsets across edits", () => {
    const trigger1 = findActiveMentionTrigger("Chào @duong", 11);
    expect(trigger1).not.toBeNull();

    const step1 = applyMentionSelection(
      "Chào @duong",
      trigger1!,
      { uid: "100001", name: "Nguyễn Quốc Đương", avatar: null, isAll: false },
      [],
    );
    expect(step1.text).toBe("Chào @Nguyễn Quốc Đương ");
    expect(step1.caret).toBe("Chào @Nguyễn Quốc Đương ".length);
    expect(step1.mentions).toEqual([
      {
        uid: "100001",
        label: "@Nguyễn Quốc Đương",
        start: 5,
        end: 23,
        type: MENTION_TYPE_USER,
      },
    ]);

    const prefixedText = `👋 ${step1.text}họp nhé`;
    const shifted = reconcilePendingMentions(step1.text, prefixedText, step1.mentions);
    expect(shifted).toEqual([
      {
        uid: "100001",
        label: "@Nguyễn Quốc Đương",
        start: 8,
        end: 26,
        type: MENTION_TYPE_USER,
      },
    ]);

    const outgoing = toOutgoingMentions(`  ${prefixedText}  `, [
      {
        ...shifted[0]!,
        start: shifted[0]!.start + 2,
        end: shifted[0]!.end + 2,
      },
    ]);
    expect(outgoing).toEqual([
      {
        pos: 8,
        len: 18,
        uid: "100001",
        type: MENTION_TYPE_USER,
      },
    ]);
  });

  it("drops a pending mention if the user edits inside its tagged span", () => {
    const initialText = "@all vào họp";
    const initialMentions: PendingComposerMention[] = [
      {
        uid: MENTION_ALL_ID,
        label: "@all",
        start: 0,
        end: 4,
        type: MENTION_TYPE_ALL,
      },
    ];

    expect(reconcilePendingMentions(initialText, "@al vào họp", initialMentions)).toEqual([]);
  });
});

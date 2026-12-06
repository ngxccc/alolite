import { describe, expect, it } from "bun:test";
import type { QuickMessageItem } from "@/shared/types/ipc.generated";
import {
  applyQuickMessageSelection,
  filterQuickMessageCandidates,
  findActiveQuickMessageTrigger,
} from "./composer-quick-messages";

function sampleItem(id: number, keyword: string, title: string): QuickMessageItem {
  return {
    id,
    keyword,
    title,
    message_params: null,
    msg_type: 0,
    media_json: null,
    created_ts: 1000,
    updated_ts: 1000,
  };
}

describe("composer-quick-messages", () => {
  it("detects /keyword trigger at start of input or after whitespace", () => {
    expect(findActiveQuickMessageTrigger("/chao", 5)).toEqual({
      start: 0,
      end: 5,
      query: "chao",
    });
    expect(findActiveQuickMessageTrigger("hello /gia", 10)).toEqual({
      start: 6,
      end: 10,
      query: "gia",
    });
    expect(findActiveQuickMessageTrigger("https://example.com/path", 24)).toBeNull();
    expect(findActiveQuickMessageTrigger("/chao ban", 9)).toBeNull();
  });

  it("filters candidates using Vietnamese diacritic-insensitive matching", () => {
    const items = [
      sampleItem(1, "chao", "Xin chào quý khách"),
      sampleItem(2, "baogia", "Bảng báo giá sản phẩm"),
    ];
    expect(filterQuickMessageCandidates(items, "").length).toBe(2);
    expect(filterQuickMessageCandidates(items, "bao").map((i) => i.id)).toEqual([2]);
    expect(filterQuickMessageCandidates(items, "san pham").map((i) => i.id)).toEqual([2]);
  });

  it("replaces active trigger range with item title and computes next caret", () => {
    const trigger = findActiveQuickMessageTrigger("Alo /chao nhé", 9);
    expect(trigger).not.toBeNull();
    const res = applyQuickMessageSelection(
      "Alo /chao nhé",
      trigger!,
      sampleItem(1, "chao", "Xin chào"),
    );
    expect(res.text).toBe("Alo Xin chào nhé");
    expect(res.caret).toBe("Alo Xin chào".length);
  });
});

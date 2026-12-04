import { describe, expect, it } from "bun:test";
import { normalizeAvatarUrl, parseMultiAvatar } from "./text";

describe("normalizeAvatarUrl", () => {
  it("returns empty string for multi: composite avatars so they are never passed to img src", () => {
    expect(
      normalizeAvatarUrl(
        "multi:51;Đinh Nguyễn Bá Tài|https://s120-26-ava-talk.zadn.vn/8/abc.jpg;Lê Minh Tài|https://s120-26-ava-talk.zadn.vn/10/def.jpg",
      ),
    ).toBe("");
  });

  it("normalizes http, jxl, and default avatar URLs", () => {
    expect(normalizeAvatarUrl("http://s120.zadn.vn/jxl/avatar.jxl")).toBe(
      "https://s120.zadn.vn/jpg/avatar.jpg",
    );
    expect(normalizeAvatarUrl("https://s120.zadn.vn/default")).toBe("");
    expect(normalizeAvatarUrl("data:image/png;base64,AAA")).toBe("data:image/png;base64,AAA");
  });
});

describe("parseMultiAvatar", () => {
  it("parses multi: composite group avatar into totalMembers and normalized slots", () => {
    const parsed = parseMultiAvatar(
      "multi:51;Đinh Nguyễn Bá Tài|http://s120-26-ava-talk.zadn.vn/8/a.jxl;Lê Minh Tài|https://s120-26-ava-talk.zadn.vn/default;Dương Võ|;Nguyễn Văn Nhật Nam|https://s120-26-ava-talk.zadn.vn/2/b.jpg;Extra|https://s120.zadn.vn/c.jpg",
    );
    expect(parsed).toEqual({
      totalMembers: 51,
      slots: [
        { name: "Đinh Nguyễn Bá Tài", url: "https://s120-26-ava-talk.zadn.vn/8/a.jpg" },
        { name: "Lê Minh Tài", url: "" },
        { name: "Dương Võ", url: "" },
        { name: "Nguyễn Văn Nhật Nam", url: "https://s120-26-ava-talk.zadn.vn/2/b.jpg" },
      ],
    });
  });

  it("returns null for non-multi URLs or empty multi payloads", () => {
    expect(parseMultiAvatar("https://s120-26-ava-talk.zadn.vn/ava.jpg")).toBeNull();
    expect(parseMultiAvatar("multi:0;")).toBeNull();
    expect(parseMultiAvatar(null)).toBeNull();
  });
});

import { describe, expect, it } from "bun:test";
import type { ChatMessage } from "@/shared/types/ipc.generated";
import {
  buildGoogleMapsUrl,
  classifyMessageBubble,
  formatThreadMessagePreview,
  isOaMessage,
  isPreservedRecalledMessage,
  isSafeCardUrl,
  extractThreadSharedMedia,
  formatFileSize,
  isFileMessage,
  isPhotoMessage,
  parseCallCard,
  resolveDeliveryLabel,
  resolvePhotoMediaUrls,
  resolveVideoFileName,
  shouldHideMediaCaption,
  stickerThumbnailUrl,
} from "./messages";

function msg(patch: Partial<ChatMessage>): ChatMessage {
  return {
    id: "m1",
    sender: "A",
    text: "",
    time: "10:00",
    is_outgoing: false,
    ts: 1000,
    ...patch,
  };
}

describe("chat message utils", () => {
  it("parses voice and missed video call cards", () => {
    const voice = parseCallCard(msg({ text: "[Cuộc gọi thoại 02:15]" }));
    expect(voice?.isVideo).toBe(false);
    expect(voice?.isMissedOrFailed).toBe(false);

    const missed = parseCallCard(msg({ text: "[Cuộc gọi video nhỡ]" }));
    expect(missed?.isVideo).toBe(true);
    expect(missed?.isMissedOrFailed).toBe(true);
  });

  it("parses MessageKind::Call cards with outcome and duration metadata", () => {
    const completed = parseCallCard(
      msg({
        kind: "call",
        is_outgoing: true,
        text: "Cuộc gọi thoại (01:23)",
        call_outcome: "completed",
        call_duration_secs: 83,
      }),
    );
    expect(completed).toEqual({
      title: "Cuộc gọi thoại",
      subtitle: "Cuộc gọi đi · 01:23",
      isMissedOrFailed: false,
      isVideo: false,
      outcome: "completed",
      isOutgoing: true,
    });

    const missed = parseCallCard(
      msg({
        kind: "call",
        is_outgoing: false,
        text: "Cuộc gọi nhỡ",
        call_outcome: "missed",
      }),
    );
    expect(missed).toEqual({
      title: "Cuộc gọi nhỡ",
      subtitle: "Cuộc gọi đến bị nhỡ",
      isMissedOrFailed: true,
      isVideo: false,
      outcome: "missed",
      isOutgoing: false,
    });

    const rejected = parseCallCard(
      msg({
        kind: "call",
        is_outgoing: false,
        text: "Đã từ chối cuộc gọi",
        call_outcome: "rejected",
      }),
    );
    expect(rejected?.isMissedOrFailed).toBe(true);
    expect(rejected?.outcome).toBe("rejected");

    const cancelled = parseCallCard(
      msg({
        kind: "call",
        is_outgoing: true,
        text: "Đã hủy cuộc gọi",
        call_outcome: "cancelled",
      }),
    );
    expect(cancelled?.isMissedOrFailed).toBe(true);
    expect(cancelled?.outcome).toBe("cancelled");

    const englishIncoming = parseCallCard(msg({ text: "Incoming call", is_outgoing: false }));
    expect(englishIncoming?.title).toBe("Cuộc gọi thoại đến");
    expect(englishIncoming?.isMissedOrFailed).toBe(false);

    const englishMissed = parseCallCard(msg({ text: "Missed call", is_outgoing: false }));
    expect(englishMissed?.title).toBe("Bạn đã bỏ lỡ");
    expect(englishMissed?.isMissedOrFailed).toBe(true);
    expect(englishMissed?.outcome).toBe("missed");
  });

  it("classifies photo vs sticker vs file attachments cleanly", () => {
    expect(isPhotoMessage(msg({ text: "[Hình ảnh]", sticker_id: 123 }))).toBe(false);
    expect(isPhotoMessage(msg({ text: "[Hình ảnh]" }))).toBe(true);
    expect(
      isFileMessage(
        msg({
          link_url: "https://cdn.example/a.pdf",
          link_src: "Tập tin Zalo",
        }),
      ),
    ).toBe(true);
    expect(
      shouldHideMediaCaption(
        msg({
          text: "content://media/external/images/media/1000001052",
          link_url: "https://cdn.example/photo.jpg",
          link_src: "Hình ảnh Zalo",
        }),
      ),
    ).toBe(true);
  });

  it("builds Onion and standard sticker CDN URLs", () => {
    expect(stickerThumbnailUrl({ sticker_id: 5, cate_id: 0 })).toContain("/default/thumb/5.png");
    expect(stickerThumbnailUrl({ sticker_id: 98930, cate_id: 61900 })).toContain("eid=98930");
  });

  it("classifies message bubbles with strict precedence (recalled > sticker > call > video > photo > file > text)", () => {
    const sample: ChatMessage = {
      id: "1",
      sender: "A",
      text: "",
      time: "10:00",
      is_outgoing: false,
      ts: 1000,
    };
    expect(
      classifyMessageBubble({
        ...sample,
        text: "[Tin nhắn đã thu hồi]",
        sticker_id: 1,
        link_url: "https://cdn.example/a.jpg",
      }).kind,
    ).toBe("recalled");

    expect(
      classifyMessageBubble({
        ...sample,
        sticker_id: 42,
        link_url: "https://cdn.example/a.jpg",
      }).kind,
    ).toBe("sticker");

    expect(
      classifyMessageBubble({
        ...sample,
        kind: "call",
        call_outcome: "missed",
        text: "Cuộc gọi nhỡ",
      }).kind,
    ).toBe("call");

    expect(
      classifyMessageBubble({
        ...sample,
        kind: "video",
        link_url: "https://cdn.example/v.mp4",
      }).kind,
    ).toBe("video");

    expect(
      classifyMessageBubble({
        ...sample,
        text: "https://media.example/funny.gif",
      }).kind,
    ).toBe("photo");

    expect(
      classifyMessageBubble({
        ...sample,
        kind: "file",
        link_url: "https://cdn.example/doc.pdf",
      }).kind,
    ).toBe("file");

    expect(classifyMessageBubble({ ...sample, text: "Hello" }).kind).toBe("text");
  });

  it("extracts shared photos, files, and links while excluding recalled messages, stickers, and calls", () => {
    const sample: ChatMessage = {
      id: "0",
      sender: "A",
      text: "",
      time: "10:00",
      is_outgoing: false,
      ts: 1000,
    };
    const msgs: ChatMessage[] = [
      { ...sample, id: "recalled", text: "[Tin nhắn đã thu hồi]", link_url: "https://a.com/x.jpg" },
      { ...sample, id: "stk", sticker_id: 7, link_url: "https://a.com/stk.png" },
      { ...sample, id: "call", kind: "call", call_outcome: "completed", link_url: "https://a.com" },
      { ...sample, id: "gif", text: "https://media.example/cat.gif" },
      { ...sample, id: "file", kind: "file", link_url: "https://cdn.example/a.pdf" },
      { ...sample, id: "link", text: "Read this", link_url: "https://docs.example.com" },
    ];
    const shared = extractThreadSharedMedia(msgs);
    expect(shared.photos.map((m) => m.id)).toEqual(["gif"]);
    expect(shared.files.map((m) => m.id)).toEqual(["file"]);
    expect(shared.links.map((m) => m.id)).toEqual(["link"]);
  });

  it("resolves photo URLs, video filenames, file sizes, and delivery labels", () => {
    const sample: ChatMessage = {
      id: "1",
      sender: "A",
      text: "",
      time: "10:00",
      is_outgoing: false,
      ts: 1000,
    };
    const photo = resolvePhotoMediaUrls({
      ...sample,
      link_url: "https://cdn.zdn.vn/photo.jxl",
      link_thumb: "https://cdn.zdn.vn/thumb.jxl",
    });
    expect(photo.isGif).toBe(false);
    expect(photo.initialSrc).toContain(".jpg");
    expect(photo.fallbackSrc).toContain(".jpg");

    expect(resolveVideoFileName("clip")).toBe("clip.mp4");
    expect(resolveVideoFileName("clip.mp4")).toBe("clip.mp4");
    expect(resolveVideoFileName("[Video]")).toBe("video.mp4");

    expect(formatFileSize("512")).toBe("512 B");
    expect(formatFileSize("2048")).toBe("2.0 KB");
    expect(formatFileSize("2097152")).toBe("2.0 MB");
    expect(formatFileSize("3.5 MB")).toBe("3.5 MB");

    expect(resolveDeliveryLabel({ is_outgoing: false, delivery: "Read" })).toBeNull();
    expect(resolveDeliveryLabel({ is_outgoing: true, delivery: "Read" })).toEqual({
      label: "· Đã xem",
      emphasized: true,
    });
    expect(resolveDeliveryLabel({ is_outgoing: true, delivery: "Delivered" })).toEqual({
      label: "· Đã gửi",
      emphasized: false,
    });
  });
});

describe("preserved recalled messages", () => {
  it("classifies preserved recalled message by original content when enabled and masks when disabled", () => {
    const preserved = {
      id: "m-preserved",
      kind: "text" as const,
      sender: "Alice",
      text: "Noi dung goc",
      time: "10:00",
      is_outgoing: false,
      ts: 1000,
      is_recalled: true,
    };
    expect(isPreservedRecalledMessage(preserved, true)).toBe(true);
    expect(classifyMessageBubble(preserved, { preserveRecalledMessages: true })).toEqual({
      kind: "text",
    });
    expect(formatThreadMessagePreview(preserved, true)).toBe("[Đã thu hồi] Noi dung goc");

    // Toggle OFF masks preserved recalled message back to stub.
    expect(isPreservedRecalledMessage(preserved, false)).toBe(false);
    expect(classifyMessageBubble(preserved, { preserveRecalledMessages: false })).toEqual({
      kind: "recalled",
    });
    expect(formatThreadMessagePreview(preserved, false)).toBe("[Tin nhắn đã thu hồi]");
  });

  it("excludes preserved recalled media from InfoDrawer shared media", () => {
    const recalledPhoto = {
      id: "m-photo",
      kind: "photo" as const,
      sender: "Alice",
      text: "[Hình ảnh]",
      time: "10:01",
      is_outgoing: false,
      ts: 2000,
      is_recalled: true,
      link_url: "https://cdn.example/photo.jpg",
      link_thumb: "https://cdn.example/thumb.jpg",
      link_src: "Hình ảnh Zalo",
    };
    const shared = extractThreadSharedMedia([recalledPhoto]);
    expect(shared.photos).toHaveLength(0);
    expect(shared.files).toHaveLength(0);
    expect(shared.links).toHaveLength(0);
  });

  it("only marks photo messages as HD when wire or history metadata carries HD fields", () => {
    const basePhoto = {
      id: "m-std",
      kind: "photo" as const,
      sender: "Alice",
      text: "[Hình ảnh]",
      time: "13:18",
      is_outgoing: false,
      ts: 3000,
      link_url: "https://f10-zpg-r.zdn.vn/jpg/std.jpg",
      link_thumb: "https://f10-zpg-r.zdn.vn/jpg/thumb.jpg",
    };

    expect(resolvePhotoMediaUrls(basePhoto).isHd).toBe(false);
    expect(
      resolvePhotoMediaUrls({
        ...basePhoto,
        wire_ref: {
          fields: {
            content: { params: JSON.stringify({ width: 1080, height: 1920, hd: "", hdsize: 0 }) },
          },
        },
      }).isHd,
    ).toBe(false);

    expect(
      resolvePhotoMediaUrls({
        ...basePhoto,
        wire_ref: {
          fields: {
            content: {
              params: JSON.stringify({
                width: 1080,
                height: 1920,
                hd: "https://f10-zpg-r.zdn.vn/jpg/hd.jpg",
              }),
            },
          },
        },
      }).isHd,
    ).toBe(true);

    expect(
      resolvePhotoMediaUrls({
        ...basePhoto,
        wire_ref: {
          fields: {
            content: { params: JSON.stringify({ hdSize: "204800" }) },
          },
        },
      }).isHd,
    ).toBe(true);

    expect(
      resolvePhotoMediaUrls({
        ...basePhoto,
        kind: "gif",
        link_url: "https://media.giphy.com/test.gif",
        wire_ref: { fields: { hd: "https://media.giphy.com/test.gif" } },
      }),
    ).toMatchObject({ isGif: true, isHd: false });
  });
});

describe("rich message cards and OA helpers", () => {
  it("classifies rich_card payloads and rejects unsafe card URLs", () => {
    const locMsg = msg({
      id: "loc-1",
      kind: "location",
      text: "Ben Thanh",
      rich_card: {
        kind: "location",
        title: "Ben Thanh",
        description: "District 1",
        href: "https://maps.google.com/?q=10.77,106.69",
        thumb: null,
        latitude: 10.77,
        longitude: 106.69,
        place_id: "p1",
        is_user_location: false,
        source_id: 0,
      },
    });
    expect(classifyMessageBubble(locMsg).kind).toBe("rich_card");
    expect(isOaMessage(locMsg)).toBe(false);

    const oaMsg = msg({
      id: "oa-1",
      kind: "oa",
      text: "OA Promo",
      rich_card: {
        kind: "oa",
        items: [
          {
            title: "OA Promo",
            description: "",
            thumb: null,
            href: "https://oa.zalo.me/1",
            action_id: null,
          },
        ],
      },
    });
    expect(classifyMessageBubble(oaMsg).kind).toBe("rich_card");
    expect(isOaMessage(oaMsg)).toBe(true);

    expect(isSafeCardUrl("https://maps.google.com/?q=1")).toBe("https://maps.google.com/?q=1");
    expect(isSafeCardUrl("http://example.com/a")).toBe("http://example.com/a");
    expect(isSafeCardUrl("javascript:alert(1)")).toBeNull();
    expect(isSafeCardUrl("data:text/html,<script>1</script>")).toBeNull();
    expect(isSafeCardUrl("file:///etc/passwd")).toBeNull();
  });

  it("normalizes legacy cached raw-JSON contact cards and synthesizes Google Maps URLs", () => {
    const legacyLinkCard = msg({
      id: "cc-legacy-1",
      text: "Duyên",
      link_title: "Duyên",
      link_thumb: "https://s120-ava-talk.zadn.vn/avatar.jpg",
      link_url: "https://zalo.me/789729899",
      link_desc:
        '{"phone":"","qrCodeUrl":"https:\\/\\/qr-talk.zdn.vn\\/3\\/789729899\\/a5963b8e8fd866863fc9.jpg"}',
    });
    const classified1 = classifyMessageBubble(legacyLinkCard);
    expect(classified1.kind).toBe("rich_card");
    if (classified1.kind === "rich_card" && classified1.card.kind === "contact_card") {
      expect(classified1.card.display_name).toBe("Duyên");
      expect(classified1.card.qr_code_url).toBe(
        "https://qr-talk.zdn.vn/3/789729899/a5963b8e8fd866863fc9.jpg",
      );
      expect(classified1.card.href).toBe("https://zalo.me/789729899");
    } else {
      throw new Error("expected contact_card");
    }

    const legacyRawText = msg({
      id: "cc-legacy-2",
      text: '{"qrCodeUrl":"https:\\/\\/qr-talk.zdn.vn\\/0\\/725658900\\/91d573cda99340cd1982.jpg","gUid":"AD9EIQSRA65Q36CKOPDD6L84HD20DK00"}',
    });
    const classified2 = classifyMessageBubble(legacyRawText);
    expect(classified2.kind).toBe("rich_card");
    if (classified2.kind === "rich_card" && classified2.card.kind === "contact_card") {
      expect(classified2.card.user_id).toBe("AD9EIQSRA65Q36CKOPDD6L84HD20DK00");
      expect(classified2.card.qr_code_url).toBe(
        "https://qr-talk.zdn.vn/0/725658900/91d573cda99340cd1982.jpg",
      );
    } else {
      throw new Error("expected contact_card");
    }

    expect(buildGoogleMapsUrl(10.81878, 106.78036)).toBe(
      "https://www.google.com/maps?q=10.818780,106.780360",
    );
    expect(buildGoogleMapsUrl(null, 106.78)).toBeNull();
    expect(buildGoogleMapsUrl(Number.NaN, 106.78)).toBeNull();
  });
});

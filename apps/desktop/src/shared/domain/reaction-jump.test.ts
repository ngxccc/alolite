import { describe, expect, it } from "bun:test";
import type { ChatMessage, Thread } from "@/shared/types/ipc.generated";
import {
  isNewerReactionId,
  resolveUnreadReactionJumpTarget,
  shouldShowReactionJumpButton,
} from "./reaction-jump";

function makeMessage(id: string, ts: number, extra: Partial<ChatMessage> = {}): ChatMessage {
  return {
    id,
    sender: "An",
    text: `Tin ${id}`,
    time: "09:00",
    is_outgoing: false,
    ts,
    ...extra,
  };
}

function makeThread(
  messages: ChatMessage[],
  unreadOverride: Partial<Thread["unread"]> = {},
): Pick<Thread, "messages" | "unread"> {
  return {
    messages,
    unread: {
      last_seen_id: null,
      unread_ids: [],
      mention_ids: [],
      muted: false,
      muted_until: null,
      marked_unread: false,
      last_seen_react_id: null,
      unread_reaction: null,
      ...unreadOverride,
    },
  };
}

describe("unread-reaction jump target resolution (QC-3)", () => {
  it("resolves target message by server msg_id or client_msg_id fallback", () => {
    const messages = [
      makeMessage("100", 1000, { client_message_id: "cli_100" }),
      makeMessage("200", 2000, { client_message_id: "cli_200" }),
    ];

    const byGlobal = resolveUnreadReactionJumpTarget(
      makeThread(messages, {
        last_seen_react_id: "50",
        unread_reaction: {
          msg_id: "100",
          client_msg_id: "",
          reaction_id: "80",
          react_icon: "/-heart",
          sender_name: "An",
        },
      }),
    );
    expect(byGlobal).toEqual({
      index: 0,
      msgKey: "100",
      msgId: "100",
      clientMsgId: "cli_100",
      reactionId: "80",
      reactIcon: "/-heart",
      senderName: "An",
    });

    const byClient = resolveUnreadReactionJumpTarget(
      makeThread(messages, {
        unread_reaction: {
          msg_id: "missing_global",
          client_msg_id: "cli_200",
          reaction_id: "90",
          react_icon: "/-strong",
          sender_name: null,
        },
      }),
    );
    expect(byClient?.index).toBe(1);
    expect(byClient?.msgKey).toBe("200");

    const byClientOnly = resolveUnreadReactionJumpTarget(
      makeThread([makeMessage("", 3000, { client_message_id: "cli_300" })], {
        unread_reaction: {
          msg_id: "",
          client_msg_id: "cli_300",
          reaction_id: "95",
          react_icon: "/-heart",
          sender_name: null,
        },
      }),
    );
    expect(byClientOnly?.msgKey).toBe("cli_300");
  });

  it("returns null when reaction is seen, dismissed, or target message was recalled/deleted", () => {
    const messages = [makeMessage("100", 1000), makeMessage("200", 2000, { kind: "recall" })];

    expect(isNewerReactionId("80", "80")).toBe(false);
    expect(isNewerReactionId("79", "80")).toBe(false);
    expect(isNewerReactionId("81", "80")).toBe(true);

    expect(
      resolveUnreadReactionJumpTarget(
        makeThread(messages, {
          last_seen_react_id: "100",
          unread_reaction: {
            msg_id: "100",
            client_msg_id: "",
            reaction_id: "90",
            react_icon: "/-heart",
          },
        }),
      ),
    ).toBeNull();

    expect(
      resolveUnreadReactionJumpTarget(
        makeThread(messages, {
          unread_reaction: {
            msg_id: "100",
            client_msg_id: "",
            reaction_id: "120",
            react_icon: "/-heart",
          },
        }),
        new Set(["120"]),
      ),
    ).toBeNull();

    expect(
      resolveUnreadReactionJumpTarget(
        makeThread(messages, {
          unread_reaction: {
            msg_id: "200",
            client_msg_id: "",
            reaction_id: "125",
            react_icon: "/-heart",
          },
        }),
      ),
    ).toBeNull();
  });

  it("suppresses reaction jump button when unread jump is visible or target is already visible", () => {
    expect(
      shouldShowReactionJumpButton({
        hasTarget: true,
        unreadJumpVisible: false,
        targetAlreadyVisible: false,
      }),
    ).toBe(true);
    expect(
      shouldShowReactionJumpButton({
        hasTarget: true,
        unreadJumpVisible: true,
        targetAlreadyVisible: false,
      }),
    ).toBe(false);
    expect(
      shouldShowReactionJumpButton({
        hasTarget: true,
        unreadJumpVisible: false,
        targetAlreadyVisible: true,
      }),
    ).toBe(false);
    expect(
      shouldShowReactionJumpButton({
        hasTarget: false,
        unreadJumpVisible: false,
        targetAlreadyVisible: false,
      }),
    ).toBe(false);
  });
});

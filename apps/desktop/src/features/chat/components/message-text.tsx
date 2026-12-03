import { Fragment } from "react";
import type { ChatMessage } from "@/shared/types/ipc.generated";
import { parseMessageMentions } from "@/features/chat/utils/mentions";

export function getMentionClassName(isOutgoing: boolean, isAll: boolean): string {
  if (isOutgoing) {
    return isAll
      ? "rounded-sm bg-amber-400/20 px-1 font-semibold text-amber-200"
      : "rounded-sm bg-white/15 px-1 font-semibold text-sky-300";
  }

  return isAll
    ? "rounded-sm bg-amber-500/15 px-1 font-semibold text-amber-700 dark:bg-amber-400/20 dark:text-amber-300"
    : "rounded-sm bg-sky-500/15 px-1 font-semibold text-sky-700 dark:bg-sky-400/20 dark:text-sky-300";
}

interface MessageTextProps {
  msg: Pick<ChatMessage, "text" | "is_outgoing" | "wire_ref" | "history_source">;
  mentionNames?: readonly string[];
  className?: string;
  as?: "div" | "span";
}

export function MessageText({ msg, mentionNames, className, as = "div" }: MessageTextProps) {
  const segments = parseMessageMentions(msg, mentionNames);
  const content = segments.map((segment, index) => {
    switch (segment.kind) {
      case "text":
        return <Fragment key={index}>{segment.text}</Fragment>;
      case "mention":
        return (
          <span
            key={index}
            data-mention={segment.isAll ? "all" : "user"}
            className={getMentionClassName(msg.is_outgoing, segment.isAll)}
          >
            {segment.text}
          </span>
        );
      default: {
        const exhaustive: never = segment;
        return exhaustive;
      }
    }
  });

  if (as === "span") {
    return <span className={className}>{content}</span>;
  }

  return <div className={className}>{content}</div>;
}

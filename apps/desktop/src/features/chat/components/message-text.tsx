import { Fragment, useMemo } from "react";
import type { ChatMessage } from "@/shared/types/ipc.generated";
import { parseMessageMentions } from "@/features/chat/utils/mentions";

export function getMentionClassName(isOutgoing: boolean, isAll: boolean): string {
  const weight = isAll ? "font-semibold" : "font-medium";
  if (isOutgoing) {
    return `${weight} text-blue-400`;
  }

  return `${weight} text-blue-600 dark:text-blue-400`;
}

interface MessageTextProps {
  msg: Pick<ChatMessage, "text" | "is_outgoing" | "wire_ref" | "history_source">;
  mentionNames?: readonly string[];
  className?: string;
  as?: "div" | "span";
}

export function MessageText({ msg, mentionNames, className, as = "div" }: MessageTextProps) {
  const segments = useMemo(() => parseMessageMentions(msg, mentionNames), [msg, mentionNames]);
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

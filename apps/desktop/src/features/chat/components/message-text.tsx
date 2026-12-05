import { Fragment, useMemo } from "react";
import { openSafeExternalUrl } from "@/shared/commands";
import type { ChatMessage } from "@/shared/types/ipc.generated";
import { splitTextWithUrls } from "@/features/chat/utils/links";
import { parseMessageMentions } from "@/features/chat/utils/mentions";

export function getMentionClassName(isOutgoing: boolean, isAll: boolean): string {
  const weight = isAll ? "font-semibold" : "font-medium";
  if (isOutgoing) {
    return `${weight} text-blue-400`;
  }

  return `${weight} text-blue-600 dark:text-blue-400`;
}

function getInlineLinkClassName(isOutgoing: boolean): string {
  if (isOutgoing) {
    return "underline underline-offset-2 text-blue-300 hover:text-blue-200 cursor-pointer";
  }

  return "underline underline-offset-2 text-primary hover:opacity-80 cursor-pointer";
}

interface MessageTextProps {
  msg: Pick<ChatMessage, "text" | "is_outgoing" | "wire_ref" | "history_source">;
  mentionNames?: readonly string[];
  className?: string;
  as?: "div" | "span";
}

export function MessageText({ msg, mentionNames, className, as = "div" }: MessageTextProps) {
  const segments = useMemo(() => parseMessageMentions(msg, mentionNames), [msg, mentionNames]);
  const linkClassName = getInlineLinkClassName(msg.is_outgoing);
  const content = segments.map((segment, index) => {
    switch (segment.kind) {
      case "text": {
        const parts = splitTextWithUrls(segment.text);
        if (parts.length === 1 && parts[0]?.kind === "text") {
          return <Fragment key={index}>{segment.text}</Fragment>;
        }
        return (
          <Fragment key={index}>
            {parts.map((part, partIdx) =>
              part.kind === "link" ? (
                <a
                  key={`${index}-${partIdx}`}
                  href={part.url}
                  onClick={(e) => {
                    e.preventDefault();
                    void openSafeExternalUrl(part.url);
                  }}
                  className={linkClassName}
                >
                  {part.text}
                </a>
              ) : (
                <Fragment key={`${index}-${partIdx}`}>{part.text}</Fragment>
              ),
            )}
          </Fragment>
        );
      }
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

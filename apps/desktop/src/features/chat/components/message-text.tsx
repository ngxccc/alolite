import { Fragment, type ReactNode, useMemo } from "react";
import { openSafeExternalUrl } from "@/shared/commands";
import { stripFallbackMediaPrefix } from "@/shared/domain/messages";
import type { ChatMessage } from "@/shared/types/ipc.generated";
import { parseMessageMentions } from "@/features/chat/utils/mentions";
import { parseRichTextNodes, type RichTextNode } from "@/features/chat/utils/rich-text";

export function getMentionClassName(isOutgoing: boolean, isAll: boolean): string {
  const weight = isAll ? "font-semibold" : "font-medium";
  if (isOutgoing) {
    return `${weight} text-bubble-out-foreground underline decoration-bubble-out-foreground/70 underline-offset-2`;
  }

  return `${weight} text-primary`;
}

function getInlineLinkClassName(isOutgoing: boolean): string {
  if (isOutgoing) {
    return "underline underline-offset-2 text-bubble-out-foreground hover:text-bubble-out-foreground/85 cursor-pointer";
  }

  return "underline underline-offset-2 text-primary hover:opacity-80 cursor-pointer";
}

function getInlineCodeClassName(isOutgoing: boolean): string {
  if (isOutgoing) {
    return "rounded bg-bubble-out-foreground/15 px-1 py-0.5 text-[0.9em]";
  }

  return "rounded bg-muted px-1 py-0.5 text-[0.9em]";
}

function renderRichTextNodes(
  nodes: RichTextNode[],
  keyPrefix: string,
  linkClassName: string,
  codeClassName: string,
): ReactNode[] {
  return nodes.map((node, idx) => {
    const key = `${keyPrefix}-${idx}`;
    switch (node.kind) {
      case "text":
        return <Fragment key={key}>{node.text}</Fragment>;
      case "link": {
        let safeHref: string | null = null;
        try {
          const parsed = new URL(node.url);
          if (parsed.protocol === "https:" || parsed.protocol === "http:") {
            safeHref = parsed.href;
          }
        } catch {
          safeHref = null;
        }
        if (!safeHref) {
          return <Fragment key={key}>{node.text}</Fragment>;
        }
        return (
          <a
            key={key}
            href={safeHref}
            onClick={(e) => {
              e.preventDefault();
              void openSafeExternalUrl(safeHref);
            }}
            className={linkClassName}
          >
            {node.text}
          </a>
        );
      }
      case "code":
        return (
          <code key={key} className={codeClassName}>
            {node.text}
          </code>
        );
      case "strong":
        return (
          <strong key={key} className="font-bold">
            {renderRichTextNodes(node.children, key, linkClassName, codeClassName)}
          </strong>
        );
      case "em":
        return (
          <em key={key} className="italic">
            {renderRichTextNodes(node.children, key, linkClassName, codeClassName)}
          </em>
        );
      case "underline":
        return (
          <u key={key} className="underline underline-offset-2">
            {renderRichTextNodes(node.children, key, linkClassName, codeClassName)}
          </u>
        );
      case "strike":
        return (
          <s key={key} className="line-through">
            {renderRichTextNodes(node.children, key, linkClassName, codeClassName)}
          </s>
        );
      default: {
        const exhaustive: never = node;
        return exhaustive;
      }
    }
  });
}

interface MessageTextProps {
  msg: Pick<ChatMessage, "text" | "is_outgoing" | "wire_ref" | "history_source">;
  mentionNames?: readonly string[];
  className?: string;
  as?: "div" | "span";
}

export function MessageText({ msg, mentionNames, className, as = "div" }: MessageTextProps) {
  const segments = useMemo(() => {
    const raw = parseMessageMentions(msg, mentionNames);
    const first = raw[0];
    if (first?.kind !== "text") return raw;
    const stripped = stripFallbackMediaPrefix(first.text);
    if (stripped === first.text) return raw;
    if (stripped.length === 0) return raw.slice(1);
    return [{ ...first, text: stripped }, ...raw.slice(1)];
  }, [msg, mentionNames]);
  const linkClassName = getInlineLinkClassName(msg.is_outgoing);
  const codeClassName = getInlineCodeClassName(msg.is_outgoing);
  const content = segments.map((segment, index) => {
    switch (segment.kind) {
      case "text": {
        const nodes = parseRichTextNodes(segment.text);
        if (nodes.length === 1 && nodes[0]?.kind === "text") {
          return <Fragment key={index}>{segment.text}</Fragment>;
        }
        return (
          <Fragment key={index}>
            {renderRichTextNodes(nodes, `${index}`, linkClassName, codeClassName)}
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

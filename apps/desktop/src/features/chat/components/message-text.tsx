import { Fragment, type ReactNode, useMemo } from "react";
import { openSafeExternalUrl } from "@/shared/commands";
import { stripFallbackMediaPrefix } from "@/shared/domain/messages";
import type { ChatMessage } from "@/shared/types/ipc.generated";
import { HighlightedText } from "@/shared/ui/highlighted-text";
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

function getSearchHighlightClassName(isOutgoing: boolean): string {
  if (isOutgoing) {
    return "rounded-xs bg-bubble-out-foreground/25 px-0.5 font-semibold text-bubble-out-foreground";
  }
  return "rounded-xs bg-warning/30 px-0.5 font-semibold text-foreground";
}

function renderTextWithHighlight(
  text: string,
  highlightQuery: string | undefined,
  highlightClassName: string,
): ReactNode {
  if (!highlightQuery?.trim()) return text;
  return (
    <HighlightedText text={text} query={highlightQuery} highlightClassName={highlightClassName} />
  );
}

function renderRichTextNodes(
  nodes: RichTextNode[],
  keyPrefix: string,
  linkClassName: string,
  codeClassName: string,
  highlightQuery: string | undefined,
  highlightClassName: string,
): ReactNode[] {
  return nodes.map((node, idx) => {
    const key = `${keyPrefix}-${idx}`;
    switch (node.kind) {
      case "text":
        return (
          <Fragment key={key}>
            {renderTextWithHighlight(node.text, highlightQuery, highlightClassName)}
          </Fragment>
        );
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
          return (
            <Fragment key={key}>
              {renderTextWithHighlight(node.text, highlightQuery, highlightClassName)}
            </Fragment>
          );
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
            {renderTextWithHighlight(node.text, highlightQuery, highlightClassName)}
          </a>
        );
      }
      case "code":
        return (
          <code key={key} className={codeClassName}>
            {renderTextWithHighlight(node.text, highlightQuery, highlightClassName)}
          </code>
        );
      case "strong":
        return (
          <strong key={key} className="font-bold">
            {renderRichTextNodes(
              node.children,
              key,
              linkClassName,
              codeClassName,
              highlightQuery,
              highlightClassName,
            )}
          </strong>
        );
      case "em":
        return (
          <em key={key} className="italic">
            {renderRichTextNodes(
              node.children,
              key,
              linkClassName,
              codeClassName,
              highlightQuery,
              highlightClassName,
            )}
          </em>
        );
      case "underline":
        return (
          <u key={key} className="underline underline-offset-2">
            {renderRichTextNodes(
              node.children,
              key,
              linkClassName,
              codeClassName,
              highlightQuery,
              highlightClassName,
            )}
          </u>
        );
      case "strike":
        return (
          <s key={key} className="line-through">
            {renderRichTextNodes(
              node.children,
              key,
              linkClassName,
              codeClassName,
              highlightQuery,
              highlightClassName,
            )}
          </s>
        );
      case "size":
        return (
          <span key={key} style={{ fontSize: `${node.sizePx}px` }}>
            {renderRichTextNodes(
              node.children,
              key,
              linkClassName,
              codeClassName,
              highlightQuery,
              highlightClassName,
            )}
          </span>
        );
      case "color":
        return (
          <span key={key} style={{ color: node.color }}>
            {renderRichTextNodes(
              node.children,
              key,
              linkClassName,
              codeClassName,
              highlightQuery,
              highlightClassName,
            )}
          </span>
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
  highlightQuery?: string;
  className?: string;
  as?: "div" | "span";
}

export function MessageText({
  msg,
  mentionNames,
  highlightQuery,
  className,
  as = "div",
}: MessageTextProps) {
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
  const highlightClassName = getSearchHighlightClassName(msg.is_outgoing);
  const content = segments.map((segment, index) => {
    switch (segment.kind) {
      case "text": {
        const lines = segment.text.split("\n");
        const hasLineFormatting = lines.some(
          (line) => /^(\[ind=\d+\])?(- |1\. )/.test(line) || /^\[ind=\d+\]/.test(line),
        );
        if (hasLineFormatting && as === "div") {
          let orderedCounter = 0;
          return (
            <Fragment key={index}>
              {lines.map((rawLine, lineIdx) => {
                let line = rawLine;
                let indentPx = 0;
                const indMatch = line.match(/^\[ind=(\d+)\]/);
                if (indMatch) {
                  const val = Number(indMatch[1]);
                  if (Number.isFinite(val) && val > 0) {
                    indentPx = Math.min(5, Math.round(val / 10)) * 16;
                  }
                  line = line.slice(indMatch[0].length);
                }
                let listPrefix = "";
                if (line.startsWith("- ")) {
                  orderedCounter = 0;
                  listPrefix = "• ";
                  line = line.slice(2);
                } else if (line.startsWith("1. ")) {
                  orderedCounter += 1;
                  listPrefix = `${orderedCounter}. `;
                  line = line.slice(3);
                } else {
                  orderedCounter = 0;
                }
                const nodes = parseRichTextNodes(line);
                const lineContent =
                  nodes.length === 1 && nodes[0]?.kind === "text"
                    ? renderTextWithHighlight(line, highlightQuery, highlightClassName)
                    : renderRichTextNodes(
                        nodes,
                        `${index}-${lineIdx}`,
                        linkClassName,
                        codeClassName,
                        highlightQuery,
                        highlightClassName,
                      );
                return (
                  <div
                    key={`${index}-l-${lineIdx}`}
                    style={indentPx > 0 ? { paddingLeft: `${indentPx}px` } : undefined}
                  >
                    {listPrefix}
                    {lineContent}
                    {line.length === 0 && !listPrefix ? "\u00A0" : null}
                  </div>
                );
              })}
            </Fragment>
          );
        }
        const nodes = parseRichTextNodes(segment.text);
        if (nodes.length === 1 && nodes[0]?.kind === "text") {
          return (
            <Fragment key={index}>
              {renderTextWithHighlight(segment.text, highlightQuery, highlightClassName)}
            </Fragment>
          );
        }
        return (
          <Fragment key={index}>
            {renderRichTextNodes(
              nodes,
              `${index}`,
              linkClassName,
              codeClassName,
              highlightQuery,
              highlightClassName,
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
            {renderTextWithHighlight(segment.text, highlightQuery, highlightClassName)}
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

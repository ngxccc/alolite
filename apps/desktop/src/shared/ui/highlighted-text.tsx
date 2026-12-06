import { Fragment, useMemo } from "react";
import { findVnMatchRanges } from "@/shared/utils/text";

export function HighlightedText({
  text,
  query,
  highlightClassName = "font-semibold text-primary",
}: {
  text: string;
  query: string;
  highlightClassName?: string;
}) {
  const parts = useMemo(() => {
    const ranges = findVnMatchRanges(text, query);
    if (ranges.length === 0) return [{ text, hit: false }];

    const out: { text: string; hit: boolean }[] = [];
    let cursor = 0;
    for (const [start, end] of ranges) {
      if (start > cursor) {
        out.push({ text: text.slice(cursor, start), hit: false });
      }
      out.push({ text: text.slice(start, end), hit: true });
      cursor = end;
    }
    if (cursor < text.length) {
      out.push({ text: text.slice(cursor), hit: false });
    }
    return out;
  }, [text, query]);

  return (
    <>
      {parts.map((part, idx) =>
        part.hit ? (
          <span key={idx} className={highlightClassName}>
            {part.text}
          </span>
        ) : (
          <Fragment key={idx}>{part.text}</Fragment>
        ),
      )}
    </>
  );
}

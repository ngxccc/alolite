import { Badge } from "@/shared/ui/badge";
import { cn } from "cn";

export const resolveReactionEmoji = (raw: string): string => {
  const clean = raw.trim();
  if (clean === "\u{1F44D}" || clean === "/-strong" || clean === "like" || clean === "3") {
    return "👍";
  }
  if (
    clean === "\u{2764}\u{FE0F}" ||
    clean === "\u{2764}" ||
    clean === "/-heart" ||
    clean === "heart" ||
    clean === "5"
  ) {
    return "❤️";
  }
  if (
    clean === "\u{1F606}" ||
    clean === ":>" ||
    clean === "smile" ||
    clean === "haha" ||
    clean === "0"
  ) {
    return "😆";
  }
  if (
    clean === "\u{1F62E}" ||
    clean === ":o" ||
    clean === "surprised" ||
    clean === "wow" ||
    clean === "32"
  ) {
    return "😮";
  }
  if (
    clean === "\u{1F622}" ||
    clean === ":-((" ||
    clean === ":-(( " ||
    clean === "cry" ||
    clean === "buồn" ||
    clean === "2"
  ) {
    return "😢";
  }
  if (
    clean === "\u{1F620}" ||
    clean === ":-h" ||
    clean === "rage" ||
    clean === "phẫn nộ" ||
    clean === "20"
  ) {
    return "😠";
  }
  if (clean === ":handclap" || clean === "clap" || clean === "46") {
    return "👏";
  }
  if (clean === "/-rose" || clean === "120") {
    return "🌹";
  }
  if (clean === "/-break" || clean === "65") {
    return "💔";
  }
  if (clean === "/-weak" || clean === "4") {
    return "👎";
  }
  if (clean === "/-ok" || clean === "68") {
    return "👌";
  }
  if (clean === "/-v" || clean === "69") {
    return "✌️";
  }
  if (clean === "/-thanks" || clean === "70") {
    return "🙏";
  }
  if (clean === "/-shit" || clean === "66") {
    return "💩";
  }
  if (clean === "101") {
    return "🎉";
  }
  return clean || "❤️";
};

export function ReactionBadge({ raw }: { raw: string }) {
  const emoji = resolveReactionEmoji(raw);
  return <span className="text-sm leading-none select-none">{emoji}</span>;
}

interface MessageReactionsChipProps {
  reactions?: string[];
  isOutgoing?: boolean;
}

export function MessageReactionsChip({ reactions, isOutgoing }: MessageReactionsChipProps) {
  if (!reactions || reactions.length === 0) return null;

  const counts = new Map<string, number>();
  for (const raw of reactions) {
    const icon = resolveReactionEmoji(raw);
    counts.set(icon, (counts.get(icon) ?? 0) + 1);
  }

  return (
    <div
      className={cn(
        "mt-1.5 flex flex-wrap items-center gap-1 select-none",
        isOutgoing ? "justify-end self-end" : "justify-start self-start",
      )}
    >
      {Array.from(counts.entries())
        .slice(0, 6)
        .map(([icon, count]) => (
          <Badge
            key={icon}
            variant="outline"
            className="gap-1 bg-background px-2 py-0.5 text-[11px] font-medium text-foreground tabular-nums"
          >
            <span className="text-xs leading-none">{icon}</span>
            <span>{count}</span>
          </Badge>
        ))}
    </div>
  );
}

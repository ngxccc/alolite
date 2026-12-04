import { useRef, useState } from "react";
import {
  Clock,
  Hand,
  Heart,
  Lightbulb,
  PawPrint,
  Smile,
  Trophy,
  Users,
  Utensils,
} from "lucide-react";
import { cn } from "cn";
import { EMOJI_CATEGORIES } from "@/features/chat/constants/emojis";
import { Button } from "@/shared/ui/button";
import { ScrollArea } from "@/shared/ui/scroll-area";
import { usePickerCatalogStore } from "@/stores";

const EMOJI_CATEGORY_META: Record<
  string,
  { label: string; icon: React.ComponentType<{ className?: string }> }
> = {
  Smileys: { label: "Mặt cười", icon: Smile },
  Gestures: { label: "Cử chỉ", icon: Hand },
  People: { label: "Con người", icon: Users },
  Animals: { label: "Động vật", icon: PawPrint },
  Food: { label: "Đồ ăn & Thức uống", icon: Utensils },
  Activities: { label: "Hoạt động", icon: Trophy },
  Objects: { label: "Đồ vật", icon: Lightbulb },
  Symbols: { label: "Biểu tượng", icon: Heart },
};

export interface EmojiTabProps {
  onPickEmoji: (emoji: string) => void;
}

export function EmojiTab({ onPickEmoji }: EmojiTabProps) {
  const recentEmojis = usePickerCatalogStore((s) => s.recentEmojis);
  const recordRecentEmoji = usePickerCatalogStore((s) => s.recordRecentEmoji);

  const categories = Object.entries(EMOJI_CATEGORIES);
  const hasRecent = recentEmojis.length > 0;
  const [activeCategory, setActiveCategory] = useState<string>(
    hasRecent ? "recent" : (categories[0]?.[0] ?? "Smileys"),
  );
  const sectionRefs = useRef<Record<string, HTMLDivElement | null>>({});

  const handleSelectEmoji = (emoji: string) => {
    recordRecentEmoji(emoji);
    onPickEmoji(emoji);
  };

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <ScrollArea className="min-h-0 flex-1">
        <div className="flex flex-col gap-3 p-2.5">
          {hasRecent ? (
            <div
              ref={(el) => {
                sectionRefs.current.recent = el;
              }}
            >
              <div className="mb-1 px-0.5 text-xs font-semibold text-muted-foreground">Gần đây</div>
              <div className="grid grid-cols-8 gap-0.5">
                {recentEmojis.map((emoji, idx) => (
                  <Button
                    key={`recent_emoji_${idx}`}
                    type="button"
                    variant="ghost"
                    onClick={() => handleSelectEmoji(emoji)}
                    className="flex h-9 w-full cursor-pointer items-center justify-center rounded-md p-0 text-xl leading-none hover:bg-accent"
                  >
                    {emoji}
                  </Button>
                ))}
              </div>
            </div>
          ) : null}
          {categories.map(([catKey, emojis]) => {
            const meta = EMOJI_CATEGORY_META[catKey];
            return (
              <div
                key={catKey}
                ref={(el) => {
                  sectionRefs.current[catKey] = el;
                }}
              >
                <div className="mb-1 px-0.5 text-xs font-semibold text-muted-foreground">
                  {meta?.label ?? catKey}
                </div>
                <div className="grid grid-cols-8 gap-0.5">
                  {emojis.map((emoji, idx) => (
                    <Button
                      key={`${catKey}_${idx}`}
                      type="button"
                      variant="ghost"
                      onClick={() => handleSelectEmoji(emoji)}
                      className="flex h-9 w-full cursor-pointer items-center justify-center rounded-md p-0 text-xl leading-none hover:bg-accent"
                    >
                      {emoji}
                    </Button>
                  ))}
                </div>
              </div>
            );
          })}
        </div>
      </ScrollArea>

      <div className="flex h-10 shrink-0 items-center justify-around border-t border-border bg-sidebar/70 px-1.5">
        {hasRecent ? (
          <Button
            type="button"
            variant="ghost"
            size="icon-sm"
            title="Gần đây"
            aria-label="Gần đây"
            onClick={() => {
              setActiveCategory("recent");
              sectionRefs.current.recent?.scrollIntoView({
                behavior: "smooth",
                block: "start",
              });
            }}
            className={cn(
              "relative h-8 w-8 rounded-md transition-colors duration-150",
              activeCategory === "recent"
                ? "bg-accent text-primary"
                : "text-muted-foreground hover:bg-accent/60 hover:text-foreground",
            )}
          >
            <Clock className="size-4" aria-hidden="true" />
          </Button>
        ) : null}
        {categories.map(([catKey]) => {
          const meta = EMOJI_CATEGORY_META[catKey];
          const Icon = meta?.icon ?? Smile;
          const isActive = activeCategory === catKey;
          return (
            <Button
              key={`emoji_cat_${catKey}`}
              type="button"
              variant="ghost"
              size="icon-sm"
              title={meta?.label ?? catKey}
              aria-label={meta?.label ?? catKey}
              onClick={() => {
                setActiveCategory(catKey);
                sectionRefs.current[catKey]?.scrollIntoView({
                  behavior: "smooth",
                  block: "start",
                });
              }}
              className={cn(
                "relative h-8 w-8 rounded-md transition-colors duration-150",
                isActive
                  ? "bg-accent text-primary"
                  : "text-muted-foreground hover:bg-accent/60 hover:text-foreground",
              )}
            >
              <Icon className="size-4" aria-hidden="true" />
            </Button>
          );
        })}
      </div>
    </div>
  );
}

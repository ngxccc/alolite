import { Users } from "lucide-react";
import { Avatar, AvatarBadge, AvatarFallback, AvatarImage } from "@/shared/ui/avatar";
import { cn } from "cn";
import { avatarColor, initialsOf, normalizeAvatarUrl, parseMultiAvatar } from "@/shared/utils/text";

interface UserAvatarProps {
  id: string;
  name: string;
  avatarUrl?: string | null;
  isGroup?: boolean;
  memberCount?: number;
  size?: number;
  mediaCache?: Record<string, string | undefined>;
  className?: string;
}

export function UserAvatar({
  id,
  name,
  avatarUrl,
  isGroup = false,
  memberCount,
  size = 38,
  mediaCache,
  className,
}: UserAvatarProps) {
  const cachedDataUrl = mediaCache?.[`ava_${id}`];
  const multi = cachedDataUrl ? null : parseMultiAvatar(avatarUrl);
  const src = cachedDataUrl || (avatarUrl ? normalizeAvatarUrl(avatarUrl) : "");
  const effectiveMemberCount = memberCount ?? multi?.totalMembers;
  const tileFontSize = Math.max(8, Math.round(size * 0.22));

  return (
    <Avatar
      style={{ width: size, height: size }}
      className={cn("shrink-0 overflow-visible", className)}
    >
      {multi ? (
        <div
          className={cn(
            "grid size-full gap-px overflow-hidden rounded-full bg-border",
            multi.slots.length > 1 ? "grid-cols-2" : "grid-cols-1",
            multi.slots.length > 2 ? "grid-rows-2" : "grid-rows-1",
          )}
        >
          {multi.slots.map((slot, idx) =>
            slot.url ? (
              <img
                key={`${slot.name}-${idx}`}
                src={slot.url}
                alt={slot.name}
                loading="lazy"
                decoding="async"
                className="size-full object-cover"
              />
            ) : (
              <span
                key={`${slot.name}-${idx}`}
                style={{
                  backgroundColor: avatarColor(slot.name),
                  fontSize: tileFontSize,
                }}
                className="flex size-full items-center justify-center font-bold text-white"
              >
                {initialsOf(slot.name)}
              </span>
            ),
          )}
        </div>
      ) : (
        <>
          {src ? <AvatarImage src={src} alt={name} loading="lazy" decoding="async" /> : null}
          <AvatarFallback
            style={{
              backgroundColor: avatarColor(name || id),
              fontSize: Math.max(11, Math.round(size * 0.36)),
            }}
            className="font-bold text-white"
          >
            {isGroup ? <Users size={Math.round(size * 0.5)} /> : initialsOf(name || "Z")}
          </AvatarFallback>
        </>
      )}
      {isGroup && effectiveMemberCount && effectiveMemberCount > 0 && size >= 36 ? (
        <AvatarBadge className="-right-1 -bottom-1 h-4 min-w-4 bg-card px-1 text-[10px] leading-none font-semibold text-muted-foreground tabular-nums ring-1 ring-border">
          <span>{effectiveMemberCount > 999 ? "999+" : effectiveMemberCount}</span>
        </AvatarBadge>
      ) : null}
    </Avatar>
  );
}

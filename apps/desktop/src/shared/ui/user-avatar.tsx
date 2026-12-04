import { Users } from "lucide-react";
import { Avatar, AvatarBadge, AvatarFallback, AvatarImage } from "@/shared/ui/avatar";
import { cn } from "cn";
import {
  avatarColor,
  initialsOf,
  normalizeAvatarUrl,
  parseMultiAvatar,
  type MultiAvatarSlot,
} from "@/shared/utils/text";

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

function renderMiniSlot(
  slot: MultiAvatarSlot,
  idx: number,
  diameter: number,
  posClass: string,
  zIndex: number,
) {
  const fontSize = Math.max(8, Math.round(diameter * 0.42));
  return (
    <span
      key={`${slot.name}-${idx}`}
      style={{ width: diameter, height: diameter, zIndex }}
      className={cn("absolute overflow-hidden rounded-full ring-1 ring-background", posClass)}
    >
      {slot.url ? (
        <img
          src={slot.url}
          alt={slot.name}
          loading="lazy"
          decoding="async"
          className="size-full object-cover"
        />
      ) : (
        <span
          style={{ backgroundColor: avatarColor(slot.name), fontSize }}
          className="flex size-full items-center justify-center font-bold text-white"
        >
          {initialsOf(slot.name)}
        </span>
      )}
    </span>
  );
}

function MultiGroupAvatar({
  slots,
  totalMembers,
  size,
}: {
  slots: MultiAvatarSlot[];
  totalMembers?: number;
  size: number;
}) {
  const showCountCircle = totalMembers !== undefined && totalMembers > 4;
  const visibleSlots = showCountCircle ? slots.slice(0, 3) : slots.slice(0, 4);
  const totalCircles = visibleSlots.length + (showCountCircle ? 1 : 0);

  if (totalCircles === 1 && visibleSlots[0]) {
    const slot = visibleSlots[0];
    return slot.url ? (
      <img
        src={slot.url}
        alt={slot.name}
        loading="lazy"
        decoding="async"
        className="size-full rounded-full object-cover"
      />
    ) : (
      <span
        style={{
          backgroundColor: avatarColor(slot.name),
          fontSize: Math.max(11, Math.round(size * 0.36)),
        }}
        className="flex size-full items-center justify-center rounded-full font-bold text-white"
      >
        {initialsOf(slot.name)}
      </span>
    );
  }

  const diameter = Math.round(size * (totalCircles === 2 ? 0.62 : 0.56));
  const positions =
    totalCircles === 2
      ? ["top-0 left-0", "right-0 bottom-0"]
      : totalCircles === 3
        ? ["top-0 left-1/2 -translate-x-1/2", "bottom-0 left-0", "right-0 bottom-0"]
        : ["top-0 left-0", "top-0 right-0", "bottom-0 left-0", "right-0 bottom-0"];

  const countLabel =
    totalMembers !== undefined && totalMembers > 99 ? "99+" : String(totalMembers ?? "");
  const countFontSize = Math.max(9, Math.round(diameter * 0.45));

  return (
    <div className="relative size-full">
      {visibleSlots.map((slot, idx) =>
        renderMiniSlot(slot, idx, diameter, positions[idx] ?? "top-0 left-0", idx + 1),
      )}
      {showCountCircle ? (
        <span
          style={{ width: diameter, height: diameter, fontSize: countFontSize, zIndex: 4 }}
          className="absolute right-0 bottom-0 flex items-center justify-center rounded-full bg-secondary font-semibold text-secondary-foreground tabular-nums ring-1 ring-background"
        >
          {countLabel}
        </span>
      ) : null}
    </div>
  );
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

  return (
    <Avatar
      style={{ width: size, height: size }}
      className={cn("shrink-0 overflow-visible", className)}
    >
      {multi ? (
        <MultiGroupAvatar slots={multi.slots} totalMembers={effectiveMemberCount} size={size} />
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
      {!multi && isGroup && effectiveMemberCount && effectiveMemberCount > 0 && size >= 36 ? (
        <AvatarBadge className="-right-1 -bottom-1 h-4 min-w-4 bg-card px-1 text-[10px] leading-none font-semibold text-muted-foreground tabular-nums ring-1 ring-border">
          <span>{effectiveMemberCount > 999 ? "999+" : effectiveMemberCount}</span>
        </AvatarBadge>
      ) : null}
    </Avatar>
  );
}

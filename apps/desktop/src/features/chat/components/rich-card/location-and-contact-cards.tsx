import { useState } from "react";
import { Copy, ExternalLink, MapPin, UserRound } from "lucide-react";
import { formatIpcError, getIpcClient } from "@/shared/api/ipc";
import { buildGoogleMapsUrl, isSafeCardUrl } from "@/shared/domain/messages";
import type { ContactCardPayload, LocationCard } from "@/shared/types/ipc.generated";
import { Button } from "@/shared/ui/button";
import { UserAvatar } from "@/shared/ui/user-avatar";
import { useChatStore, useContactsStore, useUIStore } from "@/stores";
import { cn } from "cn";
import { cardFrameClass, copyText, isGenericZaloProfileUrl, openSafeLink } from "./helpers";

export function LocationCardView({ card, flush }: { card: LocationCard; flush: boolean }) {
  const [failedThumbUrl, setFailedThumbUrl] = useState<string | null>(null);
  const candidateThumb = isSafeCardUrl(card.thumb);
  const safeThumb = candidateThumb && candidateThumb !== failedThumbUrl ? candidateThumb : null;
  const safeHref = isSafeCardUrl(card.href) ?? buildGoogleMapsUrl(card.latitude, card.longitude);
  const coords =
    card.latitude != null && card.longitude != null
      ? `${card.latitude.toFixed(5)}, ${card.longitude.toFixed(5)}`
      : null;

  return (
    <div className={cardFrameClass(flush)}>
      <div className="relative h-32 w-full overflow-hidden border-b border-border/60 bg-muted/40">
        {safeThumb ? (
          <img
            src={safeThumb}
            alt={card.title || "Bản đồ vị trí"}
            className="h-full w-full object-cover"
            loading="lazy"
            onError={() => setFailedThumbUrl(safeThumb)}
          />
        ) : (
          <div className="relative flex h-full w-full items-center justify-center">
            <svg
              aria-hidden="true"
              className="absolute inset-0 h-full w-full text-border/70"
              viewBox="0 0 288 128"
              fill="none"
              preserveAspectRatio="none"
            >
              <path
                d="M0 32H288M0 64H288M0 96H288M48 0V128M112 0V128M176 0V128M240 0V128"
                stroke="currentColor"
                strokeWidth="1"
              />
              <path
                d="M16 118L108 72L188 86L276 22"
                stroke="currentColor"
                strokeWidth="2.5"
                strokeOpacity="0.65"
              />
            </svg>
            <div className="relative flex h-9 w-9 items-center justify-center rounded-full border border-border bg-background/95 text-primary shadow-xs">
              <MapPin className="h-4.5 w-4.5" aria-hidden="true" />
            </div>
          </div>
        )}
        {safeHref ? (
          <Button
            type="button"
            variant="secondary"
            size="xs"
            onClick={() => openSafeLink(safeHref)}
            className="absolute top-2 left-2 h-7 gap-1 border border-border/80 bg-background/90 px-2.5 text-xs font-medium text-foreground shadow-xs backdrop-blur-xs hover:bg-background"
          >
            <span>Mở bản đồ</span>
            <ExternalLink className="h-3 w-3" aria-hidden="true" />
          </Button>
        ) : null}
      </div>
      <div className="space-y-1 px-3 py-2.5">
        <div className="flex items-start gap-1.5">
          <MapPin className="mt-0.5 h-3.5 w-3.5 shrink-0 text-primary" aria-hidden="true" />
          <div className="min-w-0 flex-1">
            <p className="truncate text-sm font-medium">{card.title || "Vị trí được chia sẻ"}</p>
            {card.description ? (
              <p className="line-clamp-2 text-xs text-muted-foreground">{card.description}</p>
            ) : null}
            {coords ? (
              <p className="mt-0.5 text-[11px] text-muted-foreground tabular-nums">{coords}</p>
            ) : null}
          </div>
        </div>
      </div>
    </div>
  );
}

export function ContactCardView({
  card,
  flush,
  onNotify,
}: {
  card: ContactCardPayload;
  flush: boolean;
  onNotify?: (message: string) => void;
}) {
  const [failedQrUrl, setFailedQrUrl] = useState<string | null>(null);
  const candidateAvatar = isSafeCardUrl(card.avatar);
  const candidateQr = isSafeCardUrl(card.qr_code_url);
  const safeQr = candidateQr && candidateQr !== failedQrUrl ? candidateQr : null;
  const safeHref = isSafeCardUrl(card.href);
  const externalProfileHref = safeHref && !isGenericZaloProfileUrl(safeHref) ? safeHref : null;
  const displayName = card.display_name.trim() || "Danh thiếp Zalo";
  const threadAvatar = useChatStore((s) =>
    card.user_id ? s.threadsById[card.user_id]?.avatar : undefined,
  );
  const hasInAppProfile = Boolean(card.phone?.trim() || card.user_id.trim());
  const canOpenProfile = hasInAppProfile || Boolean(externalProfileHref);

  const handleOpenProfile = () => {
    const cleanPhone = card.phone?.trim() ?? "";
    const cleanUid = card.user_id.trim();
    if (cleanUid) {
      useUIStore.getState().setProfileModalUser({
        userId: cleanUid,
        name: displayName,
        avatar: candidateAvatar ?? threadAvatar ?? undefined,
      });
      return;
    }
    if (cleanPhone) {
      const ui = useUIStore.getState();
      const contacts = useContactsStore.getState();
      ui.setActiveSection("chat");
      ui.requestSidebarSearchFocus();
      useChatStore.getState().setSearchQuery(cleanPhone);
      contacts.setPhoneLookupError(null);
      contacts.setPhoneLookupLoading(true);
      void getIpcClient()
        .lookupPhone(cleanPhone)
        .catch((err) => {
          useContactsStore.getState().setPhoneLookupError(formatIpcError(err));
        });
      return;
    }
    if (externalProfileHref) {
      openSafeLink(externalProfileHref);
    }
  };

  return (
    <div className={cardFrameClass(flush)}>
      <div className="flex items-center justify-between gap-3 px-3 py-3">
        <div className="flex min-w-0 flex-1 items-center gap-2.5">
          <UserAvatar
            id={card.user_id || displayName}
            name={displayName}
            avatarUrl={candidateAvatar ?? threadAvatar}
            size={40}
          />
          <div className="min-w-0 flex-1">
            <p className="truncate text-sm font-semibold">{displayName}</p>
            {card.phone ? (
              <p className="truncate text-xs text-muted-foreground tabular-nums">{card.phone}</p>
            ) : (
              <p className="truncate text-xs text-muted-foreground">Danh thiếp Zalo</p>
            )}
          </div>
        </div>
        {safeQr ? (
          <div className="h-16 w-16 shrink-0 overflow-hidden rounded-md border border-border/60 bg-white p-1">
            <img
              src={safeQr}
              alt={`Mã QR của ${displayName}`}
              className="h-full w-full object-contain"
              loading="lazy"
              onError={() => setFailedQrUrl(safeQr)}
            />
          </div>
        ) : null}
      </div>

      {card.phone || canOpenProfile || card.user_id ? (
        <div
          className={cn(
            "flex items-center divide-x divide-border border-t border-border/70",
            flush && "border-b border-border/70",
          )}
        >
          {card.phone ? (
            <Button
              type="button"
              variant="ghost"
              size="xs"
              onClick={() => void copyText(card.phone ?? "", "số điện thoại", onNotify)}
              className="h-8 flex-1 rounded-none text-xs font-medium"
            >
              <Copy className="h-3.5 w-3.5" aria-hidden="true" />
              <span>Sao chép SĐT</span>
            </Button>
          ) : null}
          {canOpenProfile ? (
            <Button
              type="button"
              variant="ghost"
              size="xs"
              data-profile-mode={hasInAppProfile ? "in-app" : "external"}
              onClick={handleOpenProfile}
              className="h-8 flex-1 rounded-none text-xs font-medium"
            >
              {hasInAppProfile ? <UserRound className="h-3.5 w-3.5" aria-hidden="true" /> : null}
              <span>Mở hồ sơ</span>
              {!hasInAppProfile ? <ExternalLink className="h-3 w-3" aria-hidden="true" /> : null}
            </Button>
          ) : null}
          {!card.phone && !canOpenProfile && card.user_id ? (
            <Button
              type="button"
              variant="ghost"
              size="xs"
              onClick={() => void copyText(card.user_id, "mã danh thiếp", onNotify)}
              className="h-8 flex-1 rounded-none text-xs font-medium"
            >
              <Copy className="h-3.5 w-3.5" aria-hidden="true" />
              <span>Sao chép ID</span>
            </Button>
          ) : null}
        </div>
      ) : null}
    </div>
  );
}

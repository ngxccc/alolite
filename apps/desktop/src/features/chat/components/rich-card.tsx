import { useState } from "react";
import {
  Building2,
  Copy,
  ExternalLink,
  Info,
  KeyRound,
  Landmark,
  Mail,
  MapPin,
  UserRound,
} from "lucide-react";

import { formatIpcError, getIpcClient } from "@/shared/api/ipc";
import { buildGoogleMapsUrl, isSafeCardUrl } from "@/shared/domain/messages";
import type {
  BankCardPayload,
  CardActionButton,
  ContactCardPayload,
  ECardPayload,
  InfoChatCard,
  LocationCard,
  OaCardList,
  RichCardPayload,
} from "@/shared/types/ipc.generated";
import { Button } from "@/shared/ui/button";
import { UserAvatar } from "@/shared/ui/user-avatar";
import {
  openSafeExternalUrl,
  useChatStore,
  useContactsStore,
  usePickerCatalogStore,
  useUIStore,
} from "@/stores";
import { cn } from "cn";

interface RichCardMediaProps {
  card: RichCardPayload;
  flush?: boolean;
  onNotify?: (message: string) => void;
}

async function copyText(value: string, label: string, onNotify?: (message: string) => void) {
  try {
    await navigator.clipboard.writeText(value);
    onNotify?.(`Đã sao chép ${label}`);
  } catch {
    onNotify?.(`Không thể sao chép ${label}`);
  }
}

export function isGenericZaloProfileUrl(url: string | null | undefined): boolean {
  const safe = isSafeCardUrl(url);
  if (!safe) return false;
  try {
    const parsed = new URL(safe);
    const host = parsed.hostname.toLowerCase();
    const isZaloHost =
      host === "zalo.me" ||
      host === "www.zalo.me" ||
      host === "zaloapp.com" ||
      host === "www.zaloapp.com";
    if (!isZaloHost) return false;
    const path = parsed.pathname.replace(/\/+$/, "").toLowerCase();
    return path === "" || path === "/vi" || path === "/en";
  } catch {
    return false;
  }
}

function openSafeLink(url: string | null | undefined) {
  const safe = isSafeCardUrl(url);
  if (!safe) return;
  void openSafeExternalUrl(safe);
}

function cardFrameClass(flush: boolean, widthClass = "w-72"): string {
  return cn(
    widthClass,
    "max-w-full overflow-hidden text-card-foreground",
    !flush && "rounded-lg border border-border bg-card",
  );
}

function ExternalCardLink({
  href,
  label,
  compact = false,
}: {
  href: string;
  label: string;
  compact?: boolean;
}) {
  return (
    <Button
      type="button"
      variant="link"
      size="xs"
      onClick={() => openSafeLink(href)}
      className={compact ? "h-auto px-0 py-0 text-[11px]" : "h-auto px-0 py-0 text-xs"}
    >
      <span>{label}</span>
      <ExternalLink className={compact ? "h-2.5 w-2.5" : "h-3 w-3"} aria-hidden="true" />
    </Button>
  );
}

const CARD_ACTION_LABELS: Record<string, string> = {
  "action.group.open.admintool": "Quản lý nhóm",
  "action.open.sendsticker": "Gửi lời chào",
  "action.open.reminder": "Xem nhắc hẹn",
  "action.open.calendar.event": "Xem sự kiện",
};

function resolveCardActionLabel(act: CardActionButton): string {
  const mapped = CARD_ACTION_LABELS[act.action_id];
  if (mapped && (!act.title || act.title === act.action_id)) {
    return mapped;
  }
  return act.title || act.action_id;
}

function ActionRow({
  actions,
  onNotify,
}: {
  actions: readonly CardActionButton[];
  onNotify?: (message: string) => void;
}) {
  if (actions.length === 0) return null;
  return (
    <div className="mt-2 flex flex-wrap gap-1.5">
      {actions.map((act, idx) => {
        const safeHref = isSafeCardUrl(act.href);
        const label = resolveCardActionLabel(act);
        return (
          <Button
            key={`${act.action_id}-${idx}`}
            type="button"
            variant="outline"
            size="xs"
            onClick={() => {
              if (act.action_id === "action.group.open.admintool") {
                if (!useChatStore.getState().infoDrawerOpen) {
                  useChatStore.getState().toggleInfoDrawer();
                }
                useUIStore.getState().setInfoDrawerView("manage");
                return;
              }
              if (act.action_id === "action.open.reminder") {
                if (!useChatStore.getState().infoDrawerOpen) {
                  useChatStore.getState().toggleInfoDrawer();
                }
                useUIStore.getState().setInfoDrawerView("board");
                return;
              }
              if (act.action_id === "action.open.sendsticker") {
                const { selectedThreadId, threadsById } = useChatStore.getState();
                const activeThread = selectedThreadId ? threadsById[selectedThreadId] : undefined;
                let parsedSticker: { id: number; cateId: number; type: number } | null = null;
                if (act.data) {
                  try {
                    const raw = JSON.parse(act.data) as {
                      stickerList?: {
                        id?: number;
                        catId?: number;
                        cateId?: number;
                        type?: number;
                      }[];
                      id?: number;
                      catId?: number;
                      cateId?: number;
                      type?: number;
                    };
                    const item = raw.stickerList?.[0] ?? raw;
                    const sid = Number(item.id);
                    const cid = Number(item.cateId ?? item.catId ?? 0);
                    const stype = Number(item.type ?? 1);
                    if (Number.isFinite(sid) && sid > 0) {
                      parsedSticker = { id: sid, cateId: cid, type: stype };
                    }
                  } catch {
                    parsedSticker = null;
                  }
                }
                if (activeThread && !parsedSticker) {
                  const catalog = usePickerCatalogStore.getState();
                  const pool = [
                    ...catalog.popularStickers,
                    ...catalog.onionStickers,
                    ...catalog.recentStickers,
                  ];
                  const helloItem =
                    pool.find((s) => /hello|hi|chào/i.test(s.label)) ?? pool[0] ?? null;
                  if (helloItem) {
                    parsedSticker = {
                      id: helloItem.sticker_id,
                      cateId: helloItem.cate_id,
                      type: helloItem.sticker_type,
                    };
                  }
                }
                if (activeThread && parsedSticker) {
                  void getIpcClient().sendSticker(
                    activeThread.id,
                    parsedSticker.id,
                    parsedSticker.cateId,
                    parsedSticker.type,
                    activeThread.is_group,
                  );
                } else if (activeThread) {
                  void getIpcClient()
                    .searchStickers("hello")
                    .then(() => {
                      const found = usePickerCatalogStore.getState().stickerSearchResults[0];
                      if (found) {
                        return getIpcClient().sendSticker(
                          activeThread.id,
                          found.sticker_id,
                          found.cate_id,
                          found.sticker_type,
                          activeThread.is_group,
                        );
                      }
                      onNotify?.("Chưa tải được sticker lời chào, hãy thử mở bảng sticker");
                      return undefined;
                    });
                }
                return;
              }
              if (safeHref) {
                openSafeLink(safeHref);
              } else {
                onNotify?.(label || "Thao tác không khả dụng trên bản máy tính");
              }
            }}
          >
            <span>{label}</span>
            {safeHref ? <ExternalLink className="h-3 w-3" aria-hidden="true" /> : null}
          </Button>
        );
      })}
    </div>
  );
}

function LocationCardView({ card, flush }: { card: LocationCard; flush: boolean }) {
  const [failedThumbUrl, setFailedThumbUrl] = useState<string | null>(null);
  const candidateThumb = isSafeCardUrl(card.thumb);
  const safeThumb = candidateThumb && candidateThumb !== failedThumbUrl ? candidateThumb : null;
  const safeHref = isSafeCardUrl(card.href) ?? buildGoogleMapsUrl(card.latitude, card.longitude);
  const coords =
    card.latitude !== null && card.longitude !== null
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

function ContactCardView({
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

function ECardView({
  card,
  flush,
  onNotify,
}: {
  card: ECardPayload;
  flush: boolean;
  onNotify?: (message: string) => void;
}) {
  const safeThumb = isSafeCardUrl(card.thumb);
  const safeHref = isSafeCardUrl(card.href);
  const snippet = card.preview_text.trim() || "[Thiệp]";

  const isAdminCard = card.actions.some((a) => a.action_id === "action.group.open.admintool");
  const bannerImage = safeThumb ?? (isAdminCard ? safeHref : null);
  const showSnippetRow = Boolean(snippet && snippet !== card.title.trim());

  return (
    <div className={cardFrameClass(flush)}>
      {bannerImage ? (
        <img
          src={bannerImage}
          alt={card.title || snippet}
          className="h-32 w-full object-cover"
          loading="lazy"
        />
      ) : isAdminCard ? (
        <div className="flex h-20 items-center justify-center border-b border-border/60 bg-primary/15">
          <div className="flex h-11 w-11 items-center justify-center rounded-full bg-background/90 text-primary shadow-xs">
            <KeyRound className="h-5 w-5" aria-hidden="true" />
          </div>
        </div>
      ) : null}
      <div className="space-y-1 px-3 py-2.5">
        {showSnippetRow ? (
          <div className="flex items-center gap-1.5 text-xs font-medium text-muted-foreground">
            <Mail className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
            <span className="truncate">{snippet}</span>
          </div>
        ) : null}
        {card.title ? <p className="text-sm font-medium">{card.title}</p> : null}
        {card.description ? (
          <p className="line-clamp-3 text-xs text-muted-foreground">{card.description}</p>
        ) : null}
        <ActionRow actions={card.actions} onNotify={onNotify} />
        {safeHref && !isAdminCard ? (
          <div className="pt-0.5">
            <ExternalCardLink href={safeHref} label="Xem chi tiết" />
          </div>
        ) : null}
      </div>
    </div>
  );
}

function InfoChatView({
  card,
  flush,
  onNotify,
}: {
  card: InfoChatCard;
  flush: boolean;
  onNotify?: (message: string) => void;
}) {
  return (
    <div className={cn(cardFrameClass(flush), "p-3")}>
      <div className="flex items-start gap-2">
        <Info className="mt-0.5 h-4 w-4 shrink-0 text-muted-foreground" aria-hidden="true" />
        <div className="min-w-0 flex-1 space-y-1">
          <p className="text-sm font-medium">{card.title || "Thông báo hội thoại"}</p>
          {card.description ? (
            <p className="text-xs text-muted-foreground">{card.description}</p>
          ) : null}
          <ActionRow actions={card.actions} onNotify={onNotify} />
        </div>
      </div>
    </div>
  );
}

function OaCardListView({
  card,
  flush,
  onNotify,
}: {
  card: OaCardList;
  flush: boolean;
  onNotify?: (message: string) => void;
}) {
  if (card.items.length === 0) {
    return (
      <div
        className={cn(
          "flex items-center gap-1.5 text-xs text-muted-foreground",
          flush && "px-3 py-2.5",
        )}
      >
        <Building2 className="h-3.5 w-3.5" aria-hidden="true" />
        <span>Tin nhắn Official Account</span>
      </div>
    );
  }
  const [hero, ...rest] = card.items;
  const heroThumb = isSafeCardUrl(hero?.thumb);
  const heroHref = isSafeCardUrl(hero?.href);

  return (
    <div className={cardFrameClass(flush)}>
      {hero ? (
        <div className="space-y-1.5">
          {heroThumb ? (
            <img
              src={heroThumb}
              alt={hero.title || "Official Account"}
              className="h-32 w-full object-cover"
              loading="lazy"
            />
          ) : null}
          <div className="space-y-1 px-3 pt-2 pb-2.5">
            <div className="flex items-center gap-1 text-[11px] font-medium text-muted-foreground">
              <Building2 className="h-3 w-3 shrink-0" aria-hidden="true" />
              <span>Official Account</span>
            </div>
            <p className="text-sm font-medium">{hero.title || "Tin nhắn OA"}</p>
            {hero.description ? (
              <p className="line-clamp-2 text-xs text-muted-foreground">{hero.description}</p>
            ) : null}
            <div className="flex flex-wrap items-center gap-2 pt-1">
              {heroHref ? <ExternalCardLink href={heroHref} label="Mở liên kết" /> : null}
              <Button
                type="button"
                variant="ghost"
                size="xs"
                onClick={() =>
                  void copyText(
                    heroHref ?? hero.title,
                    heroHref ? "liên kết" : "nội dung",
                    onNotify,
                  )
                }
                className="h-auto px-1.5 py-0.5 text-xs text-muted-foreground"
              >
                <Copy className="h-3 w-3" aria-hidden="true" />
                <span>{heroHref ? "Sao chép liên kết" : "Sao chép"}</span>
              </Button>
            </div>
          </div>
        </div>
      ) : null}

      {rest.length > 0 ? (
        <div className="divide-y divide-border border-t border-border">
          {rest.map((item, idx) => {
            const itemHref = isSafeCardUrl(item.href);
            const itemThumb = isSafeCardUrl(item.thumb);
            return (
              <div
                key={`${item.title}-${idx}`}
                className="flex items-center justify-between gap-2 px-3 py-2"
              >
                <div className="min-w-0 flex-1">
                  <p className="line-clamp-2 text-xs font-medium">{item.title || "Mục OA"}</p>
                  {item.description ? (
                    <p className="line-clamp-1 text-[11px] text-muted-foreground">
                      {item.description}
                    </p>
                  ) : null}
                  {itemHref ? (
                    <div className="pt-0.5">
                      <ExternalCardLink href={itemHref} label="Mở" compact />
                    </div>
                  ) : null}
                </div>
                {itemThumb ? (
                  <img
                    src={itemThumb}
                    alt={item.title || "Ảnh mục OA"}
                    className="h-10 w-10 shrink-0 rounded object-cover"
                    loading="lazy"
                  />
                ) : null}
              </div>
            );
          })}
        </div>
      ) : null}
    </div>
  );
}

const NAPAS_BIN_RE = /^\d{6}$/;
const BANK_ACCOUNT_RE = /^[A-Za-z0-9]{4,32}$/;

function buildVietQrUrl(bin: string, bankNumber: string, holderName: string): string | null {
  const cleanBin = bin.trim();
  const cleanNum = bankNumber.trim();
  if (!NAPAS_BIN_RE.test(cleanBin) || !BANK_ACCOUNT_RE.test(cleanNum)) return null;
  const query = holderName.trim() ? `?accountName=${encodeURIComponent(holderName.trim())}` : "";
  return `https://img.vietqr.io/image/${cleanBin}-${cleanNum}-compact2.svg${query}`;
}

function BankCardView({
  card,
  flush,
  onNotify,
}: {
  card: BankCardPayload;
  flush: boolean;
  onNotify?: (message: string) => void;
}) {
  const [failedLogoUrl, setFailedLogoUrl] = useState<string | null>(null);
  const [failedQrUrl, setFailedQrUrl] = useState<string | null>(null);
  const candidateLogo = isSafeCardUrl(card.bank_logo);
  const candidateQr = buildVietQrUrl(card.bin, card.bank_number, card.holder_name);
  const safeLogo = candidateLogo && candidateLogo !== failedLogoUrl ? candidateLogo : null;
  const vietQrUrl = candidateQr && candidateQr !== failedQrUrl ? candidateQr : null;

  return (
    <div className={cardFrameClass(flush, "w-76")}>
      <div className="flex items-start justify-between gap-3 px-3 py-3">
        <div className="min-w-0 flex-1 space-y-2">
          <div className="flex items-center gap-2">
            {safeLogo ? (
              <img
                src={safeLogo}
                alt={card.bank_name}
                className="h-7 w-7 shrink-0 rounded border border-border/60 bg-white object-contain p-0.5"
                loading="lazy"
                onError={() => setFailedLogoUrl(safeLogo)}
              />
            ) : (
              <div className="flex h-7 w-7 shrink-0 items-center justify-center rounded border border-border bg-muted text-muted-foreground">
                <Landmark className="h-4 w-4" aria-hidden="true" />
              </div>
            )}
            <p className="truncate text-sm font-semibold">{card.bank_name || "Ngân hàng"}</p>
          </div>
          <div className="space-y-0.5">
            {card.holder_name ? (
              <p className="truncate text-xs font-medium">{card.holder_name}</p>
            ) : null}
            <p className="truncate text-sm font-semibold tracking-wide tabular-nums">
              {card.bank_number}
            </p>
            {vietQrUrl ? (
              <p className="text-[11px] text-muted-foreground">Quét mã để chuyển khoản</p>
            ) : null}
          </div>
        </div>
        {vietQrUrl ? (
          <div className="h-20 w-20 shrink-0 overflow-hidden rounded-md border border-border/60 bg-white p-1">
            <img
              src={vietQrUrl}
              alt={`Mã VietQR ${card.bank_name}`}
              className="h-full w-full object-contain"
              loading="lazy"
              onError={() => setFailedQrUrl(vietQrUrl)}
            />
          </div>
        ) : null}
      </div>

      <div className={cn("border-t border-border/70", flush && "border-b border-border/70")}>
        <Button
          type="button"
          variant="ghost"
          size="xs"
          onClick={() => void copyText(card.bank_number, "số tài khoản", onNotify)}
          aria-label="Sao chép số tài khoản"
          className="h-8 w-full rounded-none text-xs font-medium text-primary"
        >
          <Copy className="h-3.5 w-3.5" aria-hidden="true" />
          <span>Sao chép số tài khoản</span>
        </Button>
      </div>
    </div>
  );
}

export function RichCardMedia({ card, flush = false, onNotify }: RichCardMediaProps) {
  switch (card.kind) {
    case "location":
      return <LocationCardView card={card} flush={flush} />;
    case "contact_card":
      return <ContactCardView card={card} flush={flush} onNotify={onNotify} />;
    case "e_card":
      return <ECardView card={card} flush={flush} onNotify={onNotify} />;
    case "info_chat":
      return <InfoChatView card={card} flush={flush} onNotify={onNotify} />;
    case "oa":
      return <OaCardListView card={card} flush={flush} onNotify={onNotify} />;
    case "bank_card":
      return <BankCardView card={card} flush={flush} onNotify={onNotify} />;
  }
}

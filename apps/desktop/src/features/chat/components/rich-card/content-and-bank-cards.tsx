import { useState } from "react";
import { Building2, Copy, Info, KeyRound, Landmark, Mail } from "lucide-react";
import { isSafeCardUrl } from "@/shared/domain/messages";
import type {
  BankCardPayload,
  ECardPayload,
  InfoChatCard,
  OaCardList,
} from "@/shared/types/ipc.generated";
import { Button } from "@/shared/ui/button";
import { cn } from "cn";
import { ActionRow } from "./action-row";
import { cardFrameClass, copyText, ExternalCardLink } from "./helpers";

export function ECardView({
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

export function InfoChatView({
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

export function OaCardListView({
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

export function BankCardView({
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

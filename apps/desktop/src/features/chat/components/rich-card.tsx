import {
  Building2,
  Copy,
  ExternalLink,
  Info,
  Landmark,
  MapPin,
  Sparkles,
} from "lucide-react";

import { openExternalUrl } from "@/shared/commands";
import { isSafeCardUrl } from "@/shared/domain/messages";
import type {
  BankCardPayload,
  CardActionButton,
  ECardPayload,
  InfoChatCard,
  LocationCard,
  OaCardList,
  RichCardPayload,
} from "@/shared/types/ipc.generated";
import { Button } from "@/shared/ui/button";

interface RichCardMediaProps {
  card: RichCardPayload;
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

function openSafeLink(url: string | null | undefined) {
  const safe = isSafeCardUrl(url);
  if (!safe) return;
  void openExternalUrl(safe);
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
        return (
          <Button
            key={`${act.action_id}-${idx}`}
            type="button"
            variant="outline"
            size="xs"
            onClick={() => {
              if (safeHref) {
                openSafeLink(safeHref);
              } else {
                onNotify?.(act.title || "Thao tác không khả dụng trên bản máy tính");
              }
            }}
          >
            <span>{act.title || act.action_id}</span>
            {safeHref ? <ExternalLink className="h-3 w-3" aria-hidden="true" /> : null}
          </Button>
        );
      })}
    </div>
  );
}

function LocationCardView({ card }: { card: LocationCard }) {
  const safeThumb = isSafeCardUrl(card.thumb);
  const safeHref = isSafeCardUrl(card.href);
  const coords =
    card.latitude !== null && card.longitude !== null
      ? `${card.latitude.toFixed(5)}, ${card.longitude.toFixed(5)}`
      : null;

  return (
    <div className="w-64 max-w-full overflow-hidden rounded-lg border border-border bg-card text-card-foreground">
      {safeThumb ? (
        <img
          src={safeThumb}
          alt={card.title || "Bản đồ vị trí"}
          className="h-32 w-full object-cover"
          loading="lazy"
        />
      ) : (
        <div className="flex h-20 items-center justify-center bg-muted/60 text-muted-foreground">
          <MapPin className="h-6 w-6" aria-hidden="true" />
        </div>
      )}
      <div className="space-y-1 p-2.5">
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
        {safeHref ? (
          <div className="pt-0.5">
            <ExternalCardLink href={safeHref} label="Mở bản đồ" />
          </div>
        ) : null}
      </div>
    </div>
  );
}

function ECardView({
  card,
  onNotify,
}: {
  card: ECardPayload;
  onNotify?: (message: string) => void;
}) {
  const safeThumb = isSafeCardUrl(card.thumb);
  const safeHref = isSafeCardUrl(card.href);
  const snippet = card.preview_text.trim() || "[Thiệp]";

  return (
    <div className="w-64 max-w-full overflow-hidden rounded-lg border border-border bg-card text-card-foreground">
      {safeThumb ? (
        <img
          src={safeThumb}
          alt={card.title || snippet}
          className="h-32 w-full object-cover"
          loading="lazy"
        />
      ) : null}
      <div className="space-y-1 p-2.5">
        <div className="flex items-center gap-1.5 text-xs font-medium text-muted-foreground">
          <Sparkles className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
          <span className="truncate">{snippet}</span>
        </div>
        {card.title ? <p className="text-sm font-medium">{card.title}</p> : null}
        {card.description ? (
          <p className="line-clamp-3 text-xs text-muted-foreground">{card.description}</p>
        ) : null}
        <ActionRow actions={card.actions} onNotify={onNotify} />
        {safeHref ? (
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
  onNotify,
}: {
  card: InfoChatCard;
  onNotify?: (message: string) => void;
}) {
  return (
    <div className="w-64 max-w-full rounded-lg border border-border bg-muted/50 p-2.5 text-card-foreground">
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
  onNotify,
}: {
  card: OaCardList;
  onNotify?: (message: string) => void;
}) {
  if (card.items.length === 0) {
    return (
      <div className="flex items-center gap-1.5 text-xs text-muted-foreground">
        <Building2 className="h-3.5 w-3.5" aria-hidden="true" />
        <span>Tin nhắn Official Account</span>
      </div>
    );
  }
  const [hero, ...rest] = card.items;
  const heroThumb = isSafeCardUrl(hero?.thumb);
  const heroHref = isSafeCardUrl(hero?.href);

  return (
    <div className="w-72 max-w-full overflow-hidden rounded-lg border border-border bg-card text-card-foreground">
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
          <div className="space-y-1 px-2.5 pt-2 pb-2">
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
                aria-label="Sao chép nội dung OA"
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
                className="flex items-center justify-between gap-2 px-2.5 py-2"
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

function BankCardView({
  card,
  onNotify,
}: {
  card: BankCardPayload;
  onNotify?: (message: string) => void;
}) {
  const safeLogo = isSafeCardUrl(card.bank_logo);

  return (
    <div className="w-64 max-w-full rounded-lg border border-border bg-card p-3 text-card-foreground">
      <div className="flex items-center gap-2">
        {safeLogo ? (
          <img
            src={safeLogo}
            alt={card.bank_name}
            className="h-7 w-7 shrink-0 rounded object-contain"
            loading="lazy"
          />
        ) : (
          <div className="flex h-7 w-7 shrink-0 items-center justify-center rounded bg-muted text-muted-foreground">
            <Landmark className="h-4 w-4" aria-hidden="true" />
          </div>
        )}
        <div className="min-w-0 flex-1">
          <p className="truncate text-sm font-semibold">{card.bank_name || "Ngân hàng"}</p>
          {card.holder_name ? (
            <p className="truncate text-xs text-muted-foreground">{card.holder_name}</p>
          ) : null}
        </div>
      </div>
      <div className="mt-2.5 flex items-center justify-between gap-2 rounded-md bg-muted/60 px-2.5 py-1.5">
        <span className="truncate text-sm font-medium tracking-wide tabular-nums">
          {card.bank_number}
        </span>
        <Button
          type="button"
          variant="ghost"
          size="xs"
          onClick={() => void copyText(card.bank_number, "số tài khoản", onNotify)}
          aria-label="Sao chép số tài khoản"
          className="h-auto shrink-0 px-1.5 py-0.5 text-xs text-primary"
        >
          <Copy className="h-3.5 w-3.5" aria-hidden="true" />
          <span>Sao chép</span>
        </Button>
      </div>
    </div>
  );
}

export function RichCardMedia({ card, onNotify }: RichCardMediaProps) {
  switch (card.kind) {
    case "location":
      return <LocationCardView card={card} />;
    case "e_card":
      return <ECardView card={card} onNotify={onNotify} />;
    case "info_chat":
      return <InfoChatView card={card} onNotify={onNotify} />;
    case "oa":
      return <OaCardListView card={card} onNotify={onNotify} />;
    case "bank_card":
      return <BankCardView card={card} onNotify={onNotify} />;
  }
}

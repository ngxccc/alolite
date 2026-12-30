import { ExternalLink } from "lucide-react";
import { isSafeCardUrl } from "@/shared/domain/messages";
import { Button } from "@/shared/ui/button";
import { openSafeExternalUrl } from "@/stores";
import { cn } from "cn";

export async function copyText(value: string, label: string, onNotify?: (message: string) => void) {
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

export function openSafeLink(url: string | null | undefined) {
  const safe = isSafeCardUrl(url);
  if (!safe) return;
  void openSafeExternalUrl(safe);
}

export function cardFrameClass(flush: boolean, widthClass = "w-72"): string {
  return cn(
    widthClass,
    "max-w-full overflow-hidden text-card-foreground",
    !flush && "rounded-lg border border-border bg-card",
  );
}

export function ExternalCardLink({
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

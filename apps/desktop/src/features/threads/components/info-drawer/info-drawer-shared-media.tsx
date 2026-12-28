import type { ReactNode } from "react";
import { ChevronDown, ChevronRight, FileText, Loader2 } from "lucide-react";
import { Button } from "@/shared/ui/button";
import { jxlToJpgUrl } from "@/shared/utils/text";
import type { ChatMessage } from "@/shared/types/ipc.generated";
import { useMediaUrl, type ImageViewerState } from "@/stores";

interface SectionHeaderProps {
  label: string;
  expanded: boolean;
  onToggle: () => void;
  trailing?: ReactNode;
}

export function SectionHeader({ label, expanded, onToggle, trailing }: SectionHeaderProps) {
  return (
    <Button
      type="button"
      variant="ghost"
      aria-expanded={expanded}
      onClick={onToggle}
      className="flex h-auto w-full cursor-pointer items-center justify-between rounded-none px-4 py-2.5 text-left hover:bg-accent/60"
    >
      <span className="text-xs font-semibold text-foreground">{label}</span>
      <div className="flex items-center gap-1.5 text-muted-foreground">
        {trailing}
        {expanded ? <ChevronDown className="h-4 w-4" /> : <ChevronRight className="h-4 w-4" />}
      </div>
    </Button>
  );
}

interface MediaThumbCellProps {
  msg: ChatMessage;
  onOpen: (viewer: ImageViewerState) => void;
}

export function MediaThumbCell({ msg, onOpen }: MediaThumbCellProps) {
  const key = `img_${msg.id || msg.ts}`;
  const cachedThumb = useMediaUrl(key);
  const fullUrl = msg.link_url ?? msg.link_thumb ?? "";
  const thumbSrc = cachedThumb || jxlToJpgUrl(msg.link_thumb ?? msg.link_url ?? "");

  return (
    <Button
      type="button"
      variant="ghost"
      onClick={() =>
        onOpen({
          texKey: key,
          fullUrl,
          title: msg.link_title || "Hình ảnh",
          sender: msg.sender,
          time: msg.time,
        })
      }
      className="aspect-square h-auto w-full overflow-hidden rounded border border-border bg-muted p-0 text-xs text-muted-foreground hover:opacity-90"
    >
      {thumbSrc ? (
        <img
          src={thumbSrc}
          alt="Ảnh"
          loading="lazy"
          decoding="async"
          className="h-full w-full object-cover"
        />
      ) : (
        <div className="flex h-full items-center justify-center">Ảnh</div>
      )}
    </Button>
  );
}

export function SharedFileRow({ msg }: { msg: ChatMessage }) {
  return (
    <div className="flex items-center justify-between gap-2 rounded-md border border-border bg-background p-2">
      <div className="flex min-w-0 items-center gap-2">
        <FileText className="h-4 w-4 shrink-0 text-muted-foreground" />
        <span className="truncate text-xs font-medium text-foreground">
          {msg.link_title || msg.text || "Tập tin"}
        </span>
      </div>
      <span className="shrink-0 text-[11px] text-muted-foreground tabular-nums">{msg.time}</span>
    </div>
  );
}

interface SharedLinkButtonProps {
  msg: ChatMessage;
  scanningExternalUrl: string | null;
  onOpenExternalUrl: (url: string, sourceKey: string) => void;
}

export function SharedLinkButton({
  msg,
  scanningExternalUrl,
  onOpenExternalUrl,
}: SharedLinkButtonProps) {
  const linkUrl = msg.link_url?.trim() ?? "";
  const sourceKey = `drawer:${msg.id || msg.ts}`;
  const isScanning = Boolean(linkUrl && scanningExternalUrl === sourceKey);

  return (
    <Button
      type="button"
      variant="ghost"
      disabled={!linkUrl || isScanning}
      aria-busy={isScanning}
      onClick={() => linkUrl && onOpenExternalUrl(linkUrl, sourceKey)}
      className="flex h-auto w-full flex-col items-start gap-0.5 rounded-md border border-border bg-background p-2 text-left font-normal transition-colors hover:bg-accent"
    >
      <span className="w-full truncate text-xs font-medium text-foreground">
        {msg.link_title || linkUrl}
      </span>
      <span className="flex w-full items-center gap-1 truncate text-[11px] text-muted-foreground">
        {isScanning ? (
          <>
            <Loader2 className="h-3 w-3 shrink-0 animate-spin" aria-hidden="true" />
            <span>Đang kiểm tra an toàn liên kết…</span>
          </>
        ) : (
          linkUrl
        )}
      </span>
    </Button>
  );
}

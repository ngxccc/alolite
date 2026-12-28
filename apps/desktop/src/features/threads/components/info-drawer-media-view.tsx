import { ChevronLeft, FileText, Loader2 } from "lucide-react";
import type { ChatMessage } from "@/shared/types/ipc.generated";
import { Button } from "@/shared/ui/button";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/shared/ui/tabs";
import { jxlToJpgUrl } from "@/shared/utils/text";
import {
  openSafeExternalUrl,
  useMediaUrl,
  type ImageViewerState,
  type InfoDrawerMediaTab,
} from "@/stores";

export function MediaThumbCell({
  msg,
  onOpen,
}: {
  msg: ChatMessage;
  onOpen: (viewer: ImageViewerState) => void;
}) {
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

interface InfoDrawerMediaViewProps {
  activeTab: InfoDrawerMediaTab;
  sharedPhotos: readonly ChatMessage[];
  sharedFiles: readonly ChatMessage[];
  sharedLinks: readonly ChatMessage[];
  scanningExternalUrl: string | null;
  onTabChange: (tab: InfoDrawerMediaTab) => void;
  onOpenImage: (viewer: ImageViewerState) => void;
  onBack: () => void;
}

export function InfoDrawerMediaView({
  activeTab,
  sharedPhotos,
  sharedFiles,
  sharedLinks,
  scanningExternalUrl,
  onTabChange,
  onOpenImage,
  onBack,
}: InfoDrawerMediaViewProps) {
  return (
    <aside
      aria-label="Kho lưu trữ"
      className="fixed inset-y-0 right-0 z-40 flex h-full w-75 shrink-0 flex-col border-l border-border bg-background/95 text-foreground shadow-xl backdrop-blur-xs lg:static lg:bg-muted/20 lg:shadow-none"
    >
      <div className="relative flex h-16 shrink-0 items-center justify-center border-b border-border px-4">
        <Button
          type="button"
          variant="ghost"
          size="icon-sm"
          aria-label="Quay lại thông tin hội thoại"
          onClick={onBack}
          className="absolute left-3 h-7 w-7 text-muted-foreground hover:bg-accent hover:text-foreground"
        >
          <ChevronLeft className="h-4.5 w-4.5" aria-hidden="true" />
        </Button>
        <span className="text-sm font-semibold text-foreground">Kho lưu trữ</span>
      </div>

      <Tabs
        value={activeTab}
        onValueChange={(v) => onTabChange(v as InfoDrawerMediaTab)}
        className="flex min-h-0 flex-1 flex-col"
      >
        <div className="border-b border-border px-3">
          <TabsList variant="line" className="grid h-auto w-full grid-cols-3 p-0">
            <TabsTrigger
              value="photos"
              className="rounded-none py-2 text-xs font-medium after:bg-primary group-data-[orientation=horizontal]/tabs:after:bottom-0"
            >
              Ảnh ({sharedPhotos.length})
            </TabsTrigger>
            <TabsTrigger
              value="files"
              className="rounded-none py-2 text-xs font-medium after:bg-primary group-data-[orientation=horizontal]/tabs:after:bottom-0"
            >
              File ({sharedFiles.length})
            </TabsTrigger>
            <TabsTrigger
              value="links"
              className="rounded-none py-2 text-xs font-medium after:bg-primary group-data-[orientation=horizontal]/tabs:after:bottom-0"
            >
              Link ({sharedLinks.length})
            </TabsTrigger>
          </TabsList>
        </div>

        <TabsContent value="photos" className="mt-0 flex-1 overflow-y-auto p-3">
          {sharedPhotos.length === 0 ? (
            <p className="py-8 text-center text-xs text-muted-foreground">Chưa có hình ảnh nào</p>
          ) : (
            <div className="grid grid-cols-3 gap-1.5">
              {sharedPhotos.map((m) => (
                <MediaThumbCell key={`img_${m.id || m.ts}`} msg={m} onOpen={onOpenImage} />
              ))}
            </div>
          )}
        </TabsContent>

        <TabsContent value="files" className="mt-0 flex-1 overflow-y-auto p-3">
          {sharedFiles.length === 0 ? (
            <p className="py-8 text-center text-xs text-muted-foreground">
              Chưa có file nào được chia sẻ
            </p>
          ) : (
            <div className="flex flex-col gap-2">
              {sharedFiles.map((m) => (
                <div
                  key={m.id || m.ts}
                  className="flex items-center justify-between gap-2 rounded-md border border-border bg-background p-2"
                >
                  <div className="flex min-w-0 items-center gap-2">
                    <FileText className="h-4 w-4 shrink-0 text-muted-foreground" />
                    <span className="truncate text-xs font-medium text-foreground">
                      {m.link_title || m.text || "Tập tin"}
                    </span>
                  </div>
                  <span className="shrink-0 text-[11px] text-muted-foreground tabular-nums">
                    {m.time}
                  </span>
                </div>
              ))}
            </div>
          )}
        </TabsContent>

        <TabsContent value="links" className="mt-0 flex-1 overflow-y-auto p-3">
          {sharedLinks.length === 0 ? (
            <p className="py-8 text-center text-xs text-muted-foreground">
              Chưa có liên kết nào được chia sẻ
            </p>
          ) : (
            <div className="flex flex-col gap-2">
              {sharedLinks.map((m) => {
                const linkUrl = m.link_url?.trim() ?? "";
                const sourceKey = `drawer:${m.id || m.ts}`;
                const isScanning = Boolean(linkUrl && scanningExternalUrl === sourceKey);
                return (
                  <Button
                    key={m.id || m.ts}
                    type="button"
                    variant="ghost"
                    disabled={!linkUrl || isScanning}
                    aria-busy={isScanning}
                    onClick={() => linkUrl && void openSafeExternalUrl(linkUrl, sourceKey)}
                    className="flex h-auto w-full flex-col items-start gap-0.5 rounded-md border border-border bg-background p-2 text-left font-normal transition-colors hover:bg-accent"
                  >
                    <span className="w-full truncate text-xs font-medium text-foreground">
                      {m.link_title || linkUrl}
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
              })}
            </div>
          )}
        </TabsContent>
      </Tabs>
    </aside>
  );
}

import { ChevronLeft } from "lucide-react";
import { Button } from "@/shared/ui/button";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/shared/ui/tabs";
import type { ChatMessage } from "@/shared/types/ipc.generated";
import type { ImageViewerState, InfoDrawerMediaTab } from "@/stores";
import { MediaThumbCell, SharedFileRow, SharedLinkButton } from "./info-drawer-shared-media";

interface InfoDrawerMediaViewProps {
  activeTab: InfoDrawerMediaTab;
  sharedPhotos: ChatMessage[];
  sharedFiles: ChatMessage[];
  sharedLinks: ChatMessage[];
  scanningExternalUrl: string | null;
  onBack: () => void;
  onTabChange: (tab: InfoDrawerMediaTab) => void;
  onOpenImage: (viewer: ImageViewerState) => void;
  onOpenExternalUrl: (url: string, sourceKey: string) => void;
}

export function InfoDrawerMediaView({
  activeTab,
  sharedPhotos,
  sharedFiles,
  sharedLinks,
  scanningExternalUrl,
  onBack,
  onTabChange,
  onOpenImage,
  onOpenExternalUrl,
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
                <SharedFileRow key={m.id || m.ts} msg={m} />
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
              {sharedLinks.map((m) => (
                <SharedLinkButton
                  key={m.id || m.ts}
                  msg={m}
                  scanningExternalUrl={scanningExternalUrl}
                  onOpenExternalUrl={onOpenExternalUrl}
                />
              ))}
            </div>
          )}
        </TabsContent>
      </Tabs>
    </aside>
  );
}

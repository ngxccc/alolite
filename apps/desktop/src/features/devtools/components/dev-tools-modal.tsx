import { useEffect, useState } from "react";
import { Bug, Check, Copy, RefreshCw, ShieldAlert, Terminal, Trash2 } from "lucide-react";
import { LogCleanupPanel } from "@/shared/components/log-cleanup-panel";
import type { DevDiagnosticsSnapshot, LogEntry } from "@/shared/types/ipc.generated";
import { Badge } from "@/shared/ui/badge";
import { Button } from "@/shared/ui/button";
import { Card } from "@/shared/ui/card";
import { Dialog, DialogContent, DialogHeader, DialogTitle } from "@/shared/ui/dialog";
import { ScrollArea } from "@/shared/ui/scroll-area";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/shared/ui/tabs";
import { useUIStore } from "@/stores";
import { cn } from "cn";

export function DevToolsModal() {
  const devToolsOpen = useUIStore((s) => s.devToolsOpen);
  const setDevToolsOpen = useUIStore((s) => s.setDevToolsOpen);
  const fetchDevDiagnostics = useUIStore((s) => s.fetchDevDiagnostics);
  const showToast = useUIStore((s) => s.showToast);
  const [tab, setTab] = useState<"logs" | "scanner" | "crypto" | "cleanup">("logs");
  const [diag, setDiag] = useState<DevDiagnosticsSnapshot | null>(null);
  const [selectedLog, setSelectedLog] = useState<LogEntry | null>(null);
  const [copiedId, setCopiedId] = useState<number | null>(null);

  const load = async () => {
    const snap = await fetchDevDiagnostics();
    if (snap) setDiag(snap);
  };

  useEffect(() => {
    if (devToolsOpen) {
      void load();
    }
  }, [devToolsOpen]);

  const handleCopyPayload = async (entry: LogEntry) => {
    const text = entry.decrypted_preview ?? entry.payload_preview;
    try {
      await navigator.clipboard.writeText(text);
      setCopiedId(entry.id);
      showToast("Đã sao chép nội dung phản hồi", "info");
      window.setTimeout(() => {
        setCopiedId((prev) => (prev === entry.id ? null : prev));
      }, 1500);
    } catch {
      showToast("Không thể sao chép vào bộ nhớ tạm", "error");
    }
  };

  if (!devToolsOpen) return null;

  return (
    <Dialog open={devToolsOpen} onOpenChange={(open) => !open && setDevToolsOpen(false)}>
      <DialogContent className="flex h-140 flex-col overflow-hidden sm:max-w-4xl">
        <DialogHeader className="flex-row items-center justify-between gap-3 pr-10">
          <DialogTitle className="flex items-center gap-2">
            <Bug className="h-4 w-4 shrink-0 text-primary" aria-hidden="true" />
            <span>Công cụ kiểm tra & Chẩn đoán giao thức</span>
          </DialogTitle>
          <Button variant="outline" size="sm" className="shrink-0" onClick={() => void load()}>
            <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" /> Làm mới
          </Button>
        </DialogHeader>

        <Tabs
          value={tab}
          onValueChange={(v) => setTab(v as "logs" | "scanner" | "crypto" | "cleanup")}
          className="flex min-h-0 flex-1 flex-col gap-3 p-4"
        >
          <TabsList className="w-fit">
            <TabsTrigger value="logs" className="gap-1.5">
              <Terminal className="h-3.5 w-3.5" aria-hidden="true" /> Nhật ký HTTP (
              {diag?.logs.length ?? 0})
            </TabsTrigger>
            <TabsTrigger value="scanner" className="gap-1.5">
              <ShieldAlert className="h-3.5 w-3.5" aria-hidden="true" /> Quét chẩn đoán (
              {diag?.findings.length ?? 0})
            </TabsTrigger>
            <TabsTrigger value="crypto">Tham số giao thức</TabsTrigger>
            <TabsTrigger value="cleanup" className="gap-1.5">
              <Trash2 className="h-3.5 w-3.5" aria-hidden="true" /> Dọn log
            </TabsTrigger>
          </TabsList>

          <TabsContent value="logs" className="flex min-h-0 flex-1 gap-3 overflow-hidden">
            <ScrollArea className="w-80 shrink-0 border-r border-border pr-2">
              <div className="flex flex-col gap-1">
                {(diag?.logs ?? []).toReversed().map((e) => (
                  <Button
                    key={e.id}
                    type="button"
                    variant="ghost"
                    onClick={() => setSelectedLog(e)}
                    className={cn(
                      "flex h-auto w-full cursor-pointer items-center justify-start gap-2 rounded-md px-2.5 py-1.5 text-left text-xs",
                      selectedLog?.id === e.id
                        ? "bg-accent text-accent-foreground"
                        : "hover:bg-muted",
                    )}
                  >
                    <Badge variant={e.is_error ? "destructive" : "online"}>
                      {e.status ?? "ERR"}
                    </Badge>
                    <span className="flex-1 truncate text-xs">
                      {e.method} {e.url}
                    </span>
                    <span className="text-xs text-muted-foreground tabular-nums">
                      {e.latency_ms}ms
                    </span>
                  </Button>
                ))}
              </div>
            </ScrollArea>

            <ScrollArea className="min-h-0 min-w-0 flex-1 text-xs">
              {selectedLog ? (
                <div className="flex min-w-0 flex-col gap-2 pr-2">
                  <div className="flex items-start justify-between gap-2">
                    <div className="min-w-0 flex-1">
                      <div className="cursor-text font-bold break-all text-foreground select-text">
                        {selectedLog.method} {selectedLog.url}
                      </div>
                      <div className="mt-0.5 text-muted-foreground tabular-nums">
                        {selectedLog.timestamp} · {selectedLog.latency_ms}ms · HTTP{" "}
                        {selectedLog.status ?? "N/A"}
                      </div>
                    </div>
                    <Button
                      type="button"
                      variant="outline"
                      size="sm"
                      className="shrink-0"
                      onClick={() => void handleCopyPayload(selectedLog)}
                    >
                      {copiedId === selectedLog.id ? (
                        <Check className="h-3.5 w-3.5" aria-hidden="true" />
                      ) : (
                        <Copy className="h-3.5 w-3.5" aria-hidden="true" />
                      )}
                      <span>{copiedId === selectedLog.id ? "Đã sao chép" : "Sao chép"}</span>
                    </Button>
                  </div>
                  {selectedLog.error_msg ? (
                    <div className="cursor-text text-destructive select-text">
                      Lỗi: {selectedLog.error_msg}
                    </div>
                  ) : null}
                  <pre className="cursor-text overflow-x-auto rounded-lg border border-border bg-muted p-3 text-xs break-all whitespace-pre-wrap select-text">
                    {selectedLog.decrypted_preview ?? selectedLog.payload_preview}
                  </pre>
                </div>
              ) : (
                <div className="p-6 text-muted-foreground">
                  {diag?.dev_mode
                    ? "Chọn một request bên trái để xem chi tiết."
                    : "Chế độ ghi nhật ký HTTP chỉ bật khi chạy với cờ --dev."}
                </div>
              )}
            </ScrollArea>
          </TabsContent>

          <TabsContent value="scanner" className="min-h-0 flex-1 overflow-hidden">
            <ScrollArea className="h-full">
              <div className="flex flex-col gap-2 pr-2">
                {(diag?.findings ?? []).map((f, idx) => (
                  <Card
                    key={idx}
                    className="flex cursor-text flex-col gap-1 rounded-lg p-3 text-xs select-text"
                  >
                    <div className="font-bold text-foreground">
                      [{f.level}] {f.title}
                    </div>
                    <div className="text-muted-foreground">{f.detail}</div>
                    <div className="text-primary">Khắc phục: {f.suggestion}</div>
                  </Card>
                ))}
              </div>
            </ScrollArea>
          </TabsContent>

          <TabsContent value="crypto" className="min-h-0 flex-1 overflow-hidden">
            <ScrollArea className="h-full">
              <Card className="flex flex-col gap-0 divide-y divide-border rounded-lg px-4 py-0 text-xs">
                {[
                  ["API Version (zpw_ver)", diag?.crypto.zpw_ver],
                  ["API Type (zpw_type)", diag?.crypto.zpw_type],
                  ["Thuật toán", diag?.crypto.cipher_algo],
                  ["SignKey", diag?.crypto.sign_key_formula],
                  ["ParamCipher key bytes", `${diag?.crypto.param_cipher_key_len ?? 0} bytes`],
                ].map(([label, val]) => (
                  <div key={String(label)} className="flex items-center justify-between py-2.5">
                    <span className="text-muted-foreground">{label}</span>
                    <code className="cursor-text rounded bg-muted px-2 py-0.5 text-foreground select-text">
                      {val}
                    </code>
                  </div>
                ))}
              </Card>
            </ScrollArea>
          </TabsContent>

          <TabsContent value="cleanup" className="min-h-0 flex-1 overflow-hidden">
            <ScrollArea className="h-full">
              <Card className="rounded-lg p-4">
                <LogCleanupPanel
                  compact
                  onCleared={() => {
                    setSelectedLog(null);
                    void load();
                  }}
                />
              </Card>
            </ScrollArea>
          </TabsContent>
        </Tabs>
      </DialogContent>
    </Dialog>
  );
}

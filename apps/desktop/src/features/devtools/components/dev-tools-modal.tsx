import { useEffect, useState } from "react";
import { Bug, RefreshCw, ShieldAlert, Terminal } from "lucide-react";
import type { DevDiagnosticsSnapshot, LogEntry } from "@/shared/types/ipc.generated";
import { Badge } from "@/shared/ui/badge";
import { Button } from "@/shared/ui/button";
import { Card } from "@/shared/ui/card";
import { Dialog, DialogContent, DialogHeader, DialogTitle } from "@/shared/ui/dialog";
import { ScrollArea } from "@/shared/ui/scroll-area";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/shared/ui/tabs";
import { cn } from "cn";
import { useUIStore } from "@/stores";

export function DevToolsModal() {
  const devToolsOpen = useUIStore((s) => s.devToolsOpen);
  const setDevToolsOpen = useUIStore((s) => s.setDevToolsOpen);
  const fetchDevDiagnostics = useUIStore((s) => s.fetchDevDiagnostics);
  const [tab, setTab] = useState<"logs" | "scanner" | "crypto">("logs");
  const [diag, setDiag] = useState<DevDiagnosticsSnapshot | null>(null);
  const [selectedLog, setSelectedLog] = useState<LogEntry | null>(null);

  const load = async () => {
    const snap = await fetchDevDiagnostics();
    if (snap) setDiag(snap);
  };

  useEffect(() => {
    if (devToolsOpen) {
      void load();
    }
  }, [devToolsOpen]);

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
          onValueChange={(v) => setTab(v as "logs" | "scanner" | "crypto")}
          className="flex min-h-0 flex-1 flex-col gap-3 p-4"
        >
          <TabsList className="w-fit">
            <TabsTrigger value="logs" className="gap-1.5">
              <Terminal className="h-3.5 w-3.5" /> Nhật ký HTTP ({diag?.logs.length ?? 0})
            </TabsTrigger>
            <TabsTrigger value="scanner" className="gap-1.5">
              <ShieldAlert className="h-3.5 w-3.5" /> Quét chẩn đoán ({diag?.findings.length ?? 0})
            </TabsTrigger>
            <TabsTrigger value="crypto">Tham số giao thức</TabsTrigger>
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
                    <span className="flex-1 truncate font-mono text-xs">
                      {e.method} {e.url}
                    </span>
                    <span className="text-xs text-muted-foreground">{e.latency_ms}ms</span>
                  </Button>
                ))}
              </div>
            </ScrollArea>

            <ScrollArea className="min-h-0 min-w-0 flex-1 text-xs">
              {selectedLog ? (
                <div className="flex min-w-0 flex-col gap-2 pr-2">
                  <div className="font-mono font-bold break-all text-foreground">
                    {selectedLog.method} {selectedLog.url}
                  </div>
                  <div className="text-muted-foreground">
                    {selectedLog.timestamp} · {selectedLog.latency_ms}ms · HTTP{" "}
                    {selectedLog.status ?? "N/A"}
                  </div>
                  {selectedLog.error_msg ? (
                    <div className="text-destructive">Lỗi: {selectedLog.error_msg}</div>
                  ) : null}
                  <pre className="overflow-x-auto rounded-lg border border-border bg-muted p-3 font-mono text-xs break-all whitespace-pre-wrap">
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
                  <Card key={idx} className="flex flex-col gap-1 rounded-lg p-3 text-xs">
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
                    <code className="rounded bg-muted px-2 py-0.5 font-mono text-foreground">
                      {val}
                    </code>
                  </div>
                ))}
              </Card>
            </ScrollArea>
          </TabsContent>
        </Tabs>
      </DialogContent>
    </Dialog>
  );
}

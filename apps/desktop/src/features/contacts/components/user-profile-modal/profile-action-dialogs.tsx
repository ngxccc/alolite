import { Search } from "lucide-react";
import { Button } from "@/shared/ui/button";
import { Dialog, DialogContent, DialogHeader, DialogTitle } from "@/shared/ui/dialog";
import { Input } from "@/shared/ui/input";
import { Label } from "@/shared/ui/label";
import { RadioGroup, RadioGroupItem } from "@/shared/ui/radio-group";
import { ScrollArea } from "@/shared/ui/scroll-area";
import { Textarea } from "@/shared/ui/textarea";
import { UserAvatar } from "@/shared/ui/user-avatar";
import type { Thread } from "@/shared/types/ipc.generated";

const REPORT_REASONS = [
  { value: "1", label: "Nội dung nhạy cảm" },
  { value: "2", label: "Làm phiền / spam" },
  { value: "3", label: "Lừa đảo" },
  { value: "0", label: "Lý do khác" },
] as const;

export function ShareContactDialog({
  open,
  onOpenChange,
  shareFilter,
  onShareFilterChange,
  shareCandidates,
  busy,
  onShareToThread,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  shareFilter: string;
  onShareFilterChange: (value: string) => void;
  shareCandidates: readonly Thread[];
  busy: boolean;
  onShareToThread: (threadId: string, isGroup: boolean, targetName: string) => void;
}) {
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-sm overflow-hidden p-0">
        <DialogHeader className="border-b border-border px-4 py-3">
          <DialogTitle className="text-sm font-semibold">Chia sẻ danh thiếp</DialogTitle>
        </DialogHeader>
        <div className="flex flex-col gap-3 p-4">
          <div className="relative flex items-center">
            <Search className="pointer-events-none absolute left-3 h-4 w-4 text-muted-foreground" />
            <Input
              aria-label="Tìm hội thoại để chia sẻ danh thiếp"
              value={shareFilter}
              onChange={(e) => onShareFilterChange(e.target.value)}
              placeholder="Tìm hội thoại…"
              className="h-9 pl-9 text-sm"
              autoFocus
            />
          </div>
          <ScrollArea className="max-h-72 **:data-[slot=scroll-area-viewport]:max-h-72">
            <div className="flex flex-col gap-0.5">
              {shareCandidates.length === 0 ? (
                <div className="py-6 text-center text-xs text-muted-foreground">
                  Không tìm thấy hội thoại phù hợp
                </div>
              ) : (
                shareCandidates.slice(0, 40).map((t) => (
                  <Button
                    key={t.id}
                    type="button"
                    variant="ghost"
                    disabled={busy}
                    onClick={() => onShareToThread(t.id, t.is_group, t.name || t.id)}
                    className="h-11 justify-start gap-2.5 px-2.5 text-left text-sm font-normal"
                  >
                    <UserAvatar
                      id={t.id}
                      name={t.name}
                      avatarUrl={t.avatar}
                      isGroup={t.is_group}
                      size={32}
                    />
                    <span className="truncate">{t.name || t.id}</span>
                  </Button>
                ))
              )}
            </div>
          </ScrollArea>
        </div>
      </DialogContent>
    </Dialog>
  );
}

export function ReportUserDialog({
  open,
  onOpenChange,
  displayName,
  reportReason,
  onReportReasonChange,
  reportContent,
  onReportContentChange,
  busy,
  onSubmit,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  displayName: string;
  reportReason: string;
  onReportReasonChange: (value: string) => void;
  reportContent: string;
  onReportContentChange: (value: string) => void;
  busy: boolean;
  onSubmit: () => void;
}) {
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-sm">
        <DialogHeader>
          <DialogTitle className="text-sm font-semibold">Báo cáo {displayName}</DialogTitle>
        </DialogHeader>
        <div className="flex flex-col gap-3 py-1">
          <RadioGroup value={reportReason} onValueChange={onReportReasonChange} className="gap-2.5">
            {REPORT_REASONS.map((item) => (
              <div key={item.value} className="flex items-center gap-2">
                <RadioGroupItem value={item.value} id={`report-reason-${item.value}`} />
                <Label
                  htmlFor={`report-reason-${item.value}`}
                  className="cursor-pointer text-sm font-normal"
                >
                  {item.label}
                </Label>
              </div>
            ))}
          </RadioGroup>
          {reportReason === "0" ? (
            <Textarea
              aria-label="Nội dung báo cáo"
              value={reportContent}
              onChange={(e) => onReportContentChange(e.target.value)}
              placeholder="Nhập lý do báo cáo…"
              rows={3}
            />
          ) : null}
        </div>
        <div className="flex justify-end gap-2">
          <Button type="button" variant="outline" size="sm" onClick={() => onOpenChange(false)}>
            Hủy
          </Button>
          <Button type="button" variant="destructive" size="sm" disabled={busy} onClick={onSubmit}>
            Gửi báo cáo
          </Button>
        </div>
      </DialogContent>
    </Dialog>
  );
}

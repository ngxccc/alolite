import { ShieldAlert } from "lucide-react";
import { getIpcClient } from "@/shared/api/ipc";
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogMedia,
  AlertDialogTitle,
} from "@/shared/ui/alert-dialog";
import { useUIStore } from "@/stores";

export function UnsafeLinkDialog() {
  const prompt = useUIStore((s) => s.unsafeUrlPrompt);
  const setUnsafeUrlPrompt = useUIStore((s) => s.setUnsafeUrlPrompt);

  if (!prompt) return null;

  const isInvalidScheme = prompt.verdict === "invalid_scheme";
  const isUnverified = prompt.verdict === "fallback_open";

  return (
    <AlertDialog open={Boolean(prompt)} onOpenChange={(open) => !open && setUnsafeUrlPrompt(null)}>
      <AlertDialogContent>
        <AlertDialogHeader>
          <AlertDialogMedia className="bg-destructive/10 text-destructive">
            <ShieldAlert className="h-5 w-5" aria-hidden="true" />
          </AlertDialogMedia>
          <AlertDialogTitle>
            {isInvalidScheme
              ? "Liên kết không hợp lệ"
              : isUnverified
                ? "Không thể xác minh độ an toàn của liên kết"
                : "Cảnh báo liên kết không an toàn"}
          </AlertDialogTitle>
          <AlertDialogDescription>
            {isInvalidScheme
              ? "Liên kết này không sử dụng giao thức HTTP/HTTPS an toàn và đã bị chặn để bảo vệ thiết bị của bạn:"
              : isUnverified
                ? "Không thể kiểm tra độ an toàn của liên kết này (lỗi mạng hoặc hết thời gian chờ). Bạn có chắc muốn tiếp tục mở liên kết này không?"
                : "Zalo đã đánh dấu liên kết này có thể chứa mã độc hoặc nội dung lừa đảo. Bạn có chắc muốn tiếp tục truy cập không?"}
            <code className="mt-2 block max-h-24 overflow-y-auto rounded bg-muted px-2 py-1.5 text-xs break-all text-foreground">
              {prompt.url}
            </code>
          </AlertDialogDescription>
        </AlertDialogHeader>
        <AlertDialogFooter>
          <AlertDialogCancel onClick={() => setUnsafeUrlPrompt(null)}>
            {isInvalidScheme ? "Đóng" : "Hủy"}
          </AlertDialogCancel>
          {!isInvalidScheme ? (
            <AlertDialogAction
              variant="destructive"
              onClick={() => {
                const targetUrl = prompt.url;
                setUnsafeUrlPrompt(null);
                void getIpcClient().openExternalUrl(targetUrl);
              }}
            >
              Vẫn mở liên kết
            </AlertDialogAction>
          ) : null}
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}

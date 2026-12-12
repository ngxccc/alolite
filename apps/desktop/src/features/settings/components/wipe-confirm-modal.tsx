import { RotateCcw, Trash2 } from "lucide-react";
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
import { getIpcClient } from "@/shared/api/ipc";
import { clearSavedBankCards } from "@/shared/lib/saved-bank-cards";
import { useUIStore } from "@/stores";

export function WipeConfirmModal() {
  const wipeConfirmOpen = useUIStore((s) => s.wipeConfirmOpen);
  const wipeConfirmMode = useUIStore((s) => s.wipeConfirmMode);
  const setWipeConfirmOpen = useUIStore((s) => s.setWipeConfirmOpen);

  if (!wipeConfirmOpen) return null;

  const isResetAll = wipeConfirmMode === "all";

  return (
    <AlertDialog open={wipeConfirmOpen} onOpenChange={(open) => !open && setWipeConfirmOpen(false)}>
      <AlertDialogContent>
        <AlertDialogHeader>
          <AlertDialogMedia className="bg-destructive/10 text-destructive">
            {isResetAll ? <RotateCcw className="h-5 w-5" /> : <Trash2 className="h-5 w-5" />}
          </AlertDialogMedia>
          <AlertDialogTitle>
            {isResetAll ? "Đặt lại ứng dụng về mặc định" : "Xóa bộ nhớ đệm tin nhắn"}
          </AlertDialogTitle>
          <AlertDialogDescription>
            {isResetAll ? (
              <>
                Đăng xuất và xóa sạch toàn bộ tài khoản đã lưu, lịch sử tin nhắn, cài đặt và bộ nhớ
                đệm trên máy này để đưa ứng dụng về trạng thái ban đầu. Không thể hoàn tác.
              </>
            ) : (
              <>
                Xóa cơ sở dữ liệu lịch sử tin nhắn và bộ nhớ đệm danh sách hội thoại trên máy này
                rồi đồng bộ lại. Phiên đăng nhập và cài đặt tài khoản vẫn được giữ nguyên.
              </>
            )}
          </AlertDialogDescription>
        </AlertDialogHeader>
        <AlertDialogFooter>
          <AlertDialogCancel onClick={() => setWipeConfirmOpen(false)}>Hủy</AlertDialogCancel>
          <AlertDialogAction
            variant="destructive"
            onClick={() => {
              setWipeConfirmOpen(false);
              clearSavedBankCards();
              if (isResetAll) {
                void getIpcClient().resetAppData();
              } else {
                void getIpcClient().wipeLocalData();
              }
            }}
          >
            {isResetAll ? "Đặt lại" : "Xóa bộ nhớ đệm"}
          </AlertDialogAction>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}

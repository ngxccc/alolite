import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/shared/ui/alert-dialog";
import { Button } from "@/shared/ui/button";
import { Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle } from "@/shared/ui/dialog";
import { Input } from "@/shared/ui/input";

interface DeleteThreadDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  threadName: string;
  onConfirm: () => void;
}

export function DeleteThreadDialog({
  open,
  onOpenChange,
  threadName,
  onConfirm,
}: DeleteThreadDialogProps) {
  return (
    <AlertDialog open={open} onOpenChange={onOpenChange}>
      <AlertDialogContent>
        <AlertDialogHeader>
          <AlertDialogTitle>Xóa cuộc trò chuyện?</AlertDialogTitle>
          <AlertDialogDescription>
            Bạn có chắc muốn xóa cuộc trò chuyện với{" "}
            <span className="font-medium text-foreground">{threadName}</span>? Hành động này không
            thể hoàn tác.
          </AlertDialogDescription>
        </AlertDialogHeader>
        <AlertDialogFooter>
          <AlertDialogCancel>Hủy</AlertDialogCancel>
          <AlertDialogAction variant="destructive" onClick={onConfirm}>
            Xóa cuộc trò chuyện
          </AlertDialogAction>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}

interface RenameGroupDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  groupNameDraft: string;
  onGroupNameDraftChange: (value: string) => void;
  renaming: boolean;
  onSubmit: () => void;
}

export function RenameGroupDialog({
  open,
  onOpenChange,
  groupNameDraft,
  onGroupNameDraftChange,
  renaming,
  onSubmit,
}: RenameGroupDialogProps) {
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="sm:max-w-sm">
        <DialogHeader>
          <DialogTitle>Đổi tên nhóm</DialogTitle>
        </DialogHeader>
        <form
          onSubmit={(e) => {
            e.preventDefault();
            onSubmit();
          }}
          className="flex flex-col gap-3"
        >
          <Input
            value={groupNameDraft}
            onChange={(e) => onGroupNameDraftChange(e.target.value)}
            placeholder="Nhập tên nhóm mới..."
            autoFocus
          />
          <DialogFooter>
            <Button
              type="button"
              variant="outline"
              onClick={() => onOpenChange(false)}
              disabled={renaming}
            >
              Huỷ
            </Button>
            <Button type="submit" disabled={!groupNameDraft.trim() || renaming}>
              {renaming ? "Đang lưu..." : "Lưu"}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}

import { useMemo, useState } from "react";
import { AlertCircle, Check } from "lucide-react";
import { formatIpcError, getIpcClient } from "@/shared/api/ipc";
import { isCloudThread } from "@/shared/domain/threads";
import { matchesVnQuery } from "@/shared/utils/text";
import { Alert, AlertDescription } from "@/shared/ui/alert";
import { Button } from "@/shared/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/shared/ui/dialog";
import { Input } from "@/shared/ui/input";
import { Label } from "@/shared/ui/label";
import { ScrollArea } from "@/shared/ui/scroll-area";
import { UserAvatar } from "@/shared/ui/user-avatar";
import { useChatStore, useContactsStore, useUIStore } from "@/stores";

interface CreateGroupDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
}

export function CreateGroupDialog({ open, onOpenChange }: CreateGroupDialogProps) {
  const threads = useChatStore((s) => s.threads);
  const contactAliases = useContactsStore((s) => s.contactAliases);
  const showToast = useUIStore((s) => s.showToast);

  const [name, setName] = useState("");
  const [query, setQuery] = useState("");
  const [selectedIds, setSelectedIds] = useState<string[]>([]);
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const candidates = useMemo(() => {
    const seen = new Set<string>();
    const list: { id: string; name: string; avatar: string | null }[] = [];
    for (const t of threads) {
      if (t.is_group || isCloudThread(t) || !t.id || seen.has(t.id)) continue;
      seen.add(t.id);
      list.push({
        id: t.id,
        name: contactAliases[t.id] || t.name || t.id,
        avatar: t.avatar,
      });
    }
    return list;
  }, [threads, contactAliases]);

  const filteredContacts = useMemo(() => {
    const q = query.trim();
    if (!q) return candidates;
    return candidates.filter((c) => matchesVnQuery(c.name, q) || c.id.includes(q));
  }, [candidates, query]);

  const selectedSet = useMemo(() => new Set(selectedIds), [selectedIds]);

  const toggleMember = (uid: string) => {
    setSelectedIds((prev) =>
      prev.includes(uid) ? prev.filter((id) => id !== uid) : [...prev, uid],
    );
  };

  const resetForm = () => {
    setName("");
    setQuery("");
    setSelectedIds([]);
    setError(null);
  };

  const handleOpenChange = (nextOpen: boolean) => {
    if (!nextOpen) {
      resetForm();
    }
    onOpenChange(nextOpen);
  };

  const handleCreate = async () => {
    if (!name.trim() || selectedIds.length === 0 || submitting) return;
    setSubmitting(true);
    setError(null);
    try {
      await getIpcClient().createGroup(name.trim(), selectedIds);
      showToast("Đã tạo nhóm", "info");
      handleOpenChange(false);
    } catch (err) {
      setError(formatIpcError(err));
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <Dialog open={open} onOpenChange={handleOpenChange}>
      <DialogContent className="max-w-[min(calc(100%-2rem),26rem)]">
        <DialogHeader>
          <DialogTitle>Tạo nhóm</DialogTitle>
          <DialogDescription>Chọn thành viên để tạo nhóm mới.</DialogDescription>
        </DialogHeader>

        <div className="flex flex-col gap-3">
          <div className="flex flex-col gap-1.5">
            <Label htmlFor="create-group-name">Tên nhóm</Label>
            <Input
              id="create-group-name"
              placeholder="Nhập tên nhóm..."
              value={name}
              onChange={(e) => setName(e.target.value)}
            />
          </div>

          <div className="flex flex-col gap-1.5">
            <Label htmlFor="create-group-search">
              Thành viên ({selectedIds.length} người · tổng {selectedIds.length + 1})
            </Label>
            <Input
              id="create-group-search"
              placeholder="Tìm bạn bè..."
              value={query}
              onChange={(e) => setQuery(e.target.value)}
            />
          </div>

          <ScrollArea className="h-56 rounded-md border border-border p-1.5">
            {filteredContacts.length === 0 ? (
              <p className="py-8 text-center text-xs text-muted-foreground">
                Không tìm thấy liên hệ phù hợp.
              </p>
            ) : (
              <div className="flex flex-col gap-1">
                {filteredContacts.map((contact) => {
                  const checked = selectedSet.has(contact.id);
                  return (
                    <Button
                      key={contact.id}
                      type="button"
                      variant={checked ? "secondary" : "ghost"}
                      onClick={() => toggleMember(contact.id)}
                      className="h-auto w-full justify-start gap-2.5 px-2 py-1.5 font-normal"
                    >
                      <UserAvatar
                        id={contact.id}
                        name={contact.name}
                        avatarUrl={contact.avatar}
                        size={28}
                      />
                      <span className="min-w-0 flex-1 truncate text-left text-sm text-foreground">
                        {contact.name}
                      </span>
                      {checked ? (
                        <Check className="h-4 w-4 shrink-0 text-primary" aria-hidden="true" />
                      ) : null}
                    </Button>
                  );
                })}
              </div>
            )}
          </ScrollArea>

          {error ? (
            <Alert variant="destructive">
              <AlertCircle className="h-4 w-4" aria-hidden="true" />
              <AlertDescription>{error}</AlertDescription>
            </Alert>
          ) : null}
        </div>

        <DialogFooter>
          <Button
            type="button"
            variant="outline"
            onClick={() => handleOpenChange(false)}
            disabled={submitting}
          >
            Huỷ
          </Button>
          <Button
            type="button"
            onClick={() => void handleCreate()}
            disabled={!name.trim() || selectedIds.length === 0 || submitting}
          >
            {submitting ? "Đang tạo…" : "Tạo nhóm"}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

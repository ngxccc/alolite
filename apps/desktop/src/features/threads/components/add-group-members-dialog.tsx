import { useMemo, useState } from "react";
import { AlertCircle, Check } from "lucide-react";
import { formatIpcError, getIpcClient } from "@/shared/api/ipc";
import { isCloudThread } from "@/shared/domain/threads";
import type { Thread } from "@/shared/types/ipc.generated";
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
import { ScrollArea } from "@/shared/ui/scroll-area";
import { UserAvatar } from "@/shared/ui/user-avatar";
import { useChatStore, useContactsStore, useUIStore } from "@/stores";

interface AddGroupMembersDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  thread: Thread;
}

export function AddGroupMembersDialog({ open, onOpenChange, thread }: AddGroupMembersDialogProps) {
  const threads = useChatStore((s) => s.threads);
  const contactAliases = useContactsStore((s) => s.contactAliases);
  const showToast = useUIStore((s) => s.showToast);

  const [query, setQuery] = useState("");
  const [selectedIds, setSelectedIds] = useState<string[]>([]);
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const existingMemberIds = useMemo(
    () => new Set(thread.presentation.members.map((m) => m.id)),
    [thread.presentation.members],
  );

  const candidates = useMemo(() => {
    const seen = new Set<string>();
    const list: { id: string; name: string; avatar: string | null }[] = [];
    for (const t of threads) {
      if (
        t.is_group ||
        isCloudThread(t) ||
        !t.id ||
        seen.has(t.id) ||
        existingMemberIds.has(t.id)
      ) {
        continue;
      }
      seen.add(t.id);
      list.push({
        id: t.id,
        name: contactAliases[t.id] || t.name || t.id,
        avatar: t.avatar,
      });
    }
    return list;
  }, [threads, contactAliases, existingMemberIds]);

  const filteredContacts = useMemo(() => {
    const q = query.trim();
    if (!q) return candidates;
    return candidates.filter((c) => matchesVnQuery(c.name, q) || c.id.includes(q));
  }, [candidates, query]);

  const selectedSet = useMemo(() => new Set(selectedIds), [selectedIds]);

  const toggleMember = (id: string) => {
    setError(null);
    setSelectedIds((prev) => (prev.includes(id) ? prev.filter((x) => x !== id) : [...prev, id]));
  };

  const resetAndClose = () => {
    setQuery("");
    setSelectedIds([]);
    setError(null);
    onOpenChange(false);
  };

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (selectedIds.length === 0 || submitting) return;
    setSubmitting(true);
    setError(null);
    try {
      await getIpcClient().inviteGroupMembers(thread.id, selectedIds);
      showToast(`Đã thêm ${selectedIds.length} thành viên vào nhóm`, "success");
      resetAndClose();
    } catch (err) {
      setError(formatIpcError(err));
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (!next) resetAndClose();
        else onOpenChange(true);
      }}
    >
      <DialogContent className="sm:max-w-md">
        <DialogHeader>
          <DialogTitle>Thêm thành viên</DialogTitle>
          <DialogDescription>
            Chọn bạn bè để thêm vào nhóm{" "}
            <span className="font-medium text-foreground">{thread.name}</span>.
          </DialogDescription>
        </DialogHeader>

        <form onSubmit={(e) => void handleSubmit(e)} className="flex flex-col gap-3">
          <Input
            placeholder="Tìm bạn bè..."
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            autoFocus
          />

          <ScrollArea className="h-56 rounded-md border border-border p-1">
            {filteredContacts.length === 0 ? (
              <div className="flex h-48 items-center justify-center text-xs text-muted-foreground">
                Không còn bạn bè phù hợp để thêm.
              </div>
            ) : (
              <div className="flex flex-col gap-0.5">
                {filteredContacts.map((c) => {
                  const selected = selectedSet.has(c.id);
                  return (
                    <Button
                      key={c.id}
                      type="button"
                      variant="ghost"
                      onClick={() => toggleMember(c.id)}
                      className={`flex h-auto w-full cursor-pointer items-center justify-between rounded-md px-2.5 py-2 text-left text-sm font-normal transition-colors ${
                        selected ? "bg-accent text-accent-foreground" : "hover:bg-accent/50"
                      }`}
                    >
                      <span className="flex min-w-0 items-center gap-2.5">
                        <UserAvatar id={c.id} name={c.name} avatarUrl={c.avatar} size={32} />
                        <span className="truncate font-medium">{c.name}</span>
                      </span>
                      {selected ? (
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

          <DialogFooter>
            <Button type="button" variant="outline" onClick={resetAndClose} disabled={submitting}>
              Huỷ
            </Button>
            <Button type="submit" disabled={selectedIds.length === 0 || submitting}>
              {submitting ? "Đang thêm..." : `Xác nhận (${selectedIds.length})`}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}

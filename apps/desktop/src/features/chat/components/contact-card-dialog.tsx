import { useEffect, useMemo, useState } from "react";
import { Check, Loader2, Search, Send, UserRound } from "lucide-react";

import { formatIpcError, getIpcClient } from "@/shared/api/ipc";
import { isCloudThread } from "@/shared/domain/threads";
import type { ContactCardPayload, Thread } from "@/shared/types/ipc.generated";
import { Badge } from "@/shared/ui/badge";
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
import { Switch } from "@/shared/ui/switch";
import { UserAvatar } from "@/shared/ui/user-avatar";
import { foldVnSearch, matchesVnQuery } from "@/shared/utils/text";
import { useChatStore, useUIStore } from "@/stores";

export const MAX_SHAREABLE_CONTACTS = 9;
const INCLUDE_PHONE_STORAGE_KEY = "alolite.share_contact_include_phone.v1";

function loadIncludePhonePref(): boolean {
  try {
    return window.localStorage.getItem(INCLUDE_PHONE_STORAGE_KEY) === "1";
  } catch {
    return false;
  }
}

function saveIncludePhonePref(value: boolean) {
  try {
    window.localStorage.setItem(INCLUDE_PHONE_STORAGE_KEY, value ? "1" : "0");
  } catch {
    // Ignore storage quota errors in restricted webview contexts.
  }
}

export function filterShareableContacts(threads: readonly Thread[], query: string): Thread[] {
  const q = query.trim();
  return threads
    .filter((t) => !t.presentation?.hidden && !t.is_group && !isCloudThread(t))
    .filter(
      (t) =>
        !q ||
        matchesVnQuery(t.name || t.id, q) ||
        t.id.includes(q) ||
        Boolean(t.phone?.includes(q)),
    )
    .sort((a, b) => foldVnSearch(a.name || a.id).localeCompare(foldVnSearch(b.name || b.id)));
}

export function toggleSelectedContactId(
  current: readonly string[],
  contactId: string,
  max = MAX_SHAREABLE_CONTACTS,
): { next: string[]; limitReached: boolean } {
  if (current.includes(contactId)) {
    return { next: current.filter((id) => id !== contactId), limitReached: false };
  }
  if (current.length >= max) {
    return { next: [...current], limitReached: true };
  }
  return { next: [...current, contactId], limitReached: false };
}

export function buildContactCardSendPayloads(
  contacts: readonly Thread[],
  includePhone: boolean,
): ContactCardPayload[] {
  return contacts.map((contact) => ({
    user_id: contact.id,
    display_name: contact.name || contact.id,
    avatar: contact.avatar ?? null,
    phone: includePhone ? (contact.phone ?? null) : null,
    qr_code_url: null,
    href: null,
  }));
}

interface ContactCardDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  threadId: string;
  isGroup: boolean;
  threadName: string;
}

export function ContactCardDialog({
  open,
  onOpenChange,
  threadId,
  isGroup,
  threadName,
}: ContactCardDialogProps) {
  const threads = useChatStore((s) => s.threads);
  const showToast = useUIStore((s) => s.showToast);
  const [query, setQuery] = useState("");
  const [selectedIds, setSelectedIds] = useState<string[]>([]);
  const [includePhone, setIncludePhone] = useState<boolean>(() => loadIncludePhonePref());
  const [sending, setSending] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!open) {
      setQuery("");
      setSelectedIds([]);
      setSending(false);
      setError(null);
    } else {
      setIncludePhone(loadIncludePhonePref());
    }
  }, [open]);

  const contacts = useMemo(() => filterShareableContacts(threads, query), [threads, query]);
  const selectedContacts = useMemo(() => {
    const byId = new Map(threads.map((t) => [t.id, t]));
    return selectedIds.map((id) => byId.get(id)).filter((t): t is Thread => Boolean(t));
  }, [threads, selectedIds]);

  const handleToggleContact = (contactId: string) => {
    const { next, limitReached } = toggleSelectedContactId(selectedIds, contactId);
    if (limitReached) {
      setError(`Chỉ có thể chọn tối đa ${MAX_SHAREABLE_CONTACTS} danh thiếp mỗi lần gửi`);
      return;
    }
    setSelectedIds(next);
    setError(null);
  };

  const handleToggleIncludePhone = (checked: boolean) => {
    setIncludePhone(checked);
    saveIncludePhonePref(checked);
  };

  const handleSend = async () => {
    if (selectedContacts.length === 0 || sending) return;
    setSending(true);
    setError(null);
    const payloads = buildContactCardSendPayloads(selectedContacts, includePhone);
    try {
      for (const payload of payloads) {
        await getIpcClient().sendContactCard(threadId, isGroup, payload);
      }
      showToast(
        payloads.length === 1
          ? `Đã gửi danh thiếp ${payloads[0]!.display_name}`
          : `Đã gửi ${payloads.length} danh thiếp`,
      );
      onOpenChange(false);
    } catch (err) {
      setError(formatIpcError(err));
    } finally {
      setSending(false);
    }
  };

  return (
    <Dialog
      open={open}
      onOpenChange={(nextOpen) => {
        if (!nextOpen && sending) return;
        onOpenChange(nextOpen);
      }}
    >
      <DialogContent className="sm:max-w-md">
        <DialogHeader>
          <div className="flex items-center justify-between gap-2 pr-8">
            <DialogTitle>Gửi danh thiếp</DialogTitle>
            {selectedIds.length > 0 ? (
              <Badge variant="secondary" className="tabular-nums">
                Đã chọn {selectedIds.length}/{MAX_SHAREABLE_CONTACTS}
              </Badge>
            ) : null}
          </div>
          <DialogDescription>
            Chọn tối đa {MAX_SHAREABLE_CONTACTS} liên hệ để gửi danh thiếp tới {threadName}.
          </DialogDescription>
        </DialogHeader>

        {error ? (
          <p
            role="alert"
            className="rounded-md bg-destructive/10 px-3 py-2 text-xs text-destructive"
          >
            {error}
          </p>
        ) : null}

        <div className="space-y-3">
          <div className="relative">
            <Search
              className="pointer-events-none absolute top-2.5 left-2.5 h-4 w-4 text-muted-foreground"
              aria-hidden="true"
            />
            <Input
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder="Tìm danh thiếp theo tên hoặc ID"
              className="pl-8"
              autoFocus
            />
          </div>

          {contacts.length === 0 ? (
            <div className="flex flex-col items-center gap-2 rounded-lg border border-dashed border-border py-8 text-center">
              <UserRound className="h-7 w-7 text-muted-foreground" aria-hidden="true" />
              <p className="text-sm font-medium">Không tìm thấy liên hệ phù hợp</p>
            </div>
          ) : (
            <ScrollArea className="h-64 rounded-md border border-border">
              <div className="divide-y divide-border/60 p-1">
                {contacts.map((contact) => {
                  const active = selectedIds.includes(contact.id);
                  const name = contact.name || contact.id;
                  return (
                    <Button
                      key={contact.id}
                      type="button"
                      variant={active ? "secondary" : "ghost"}
                      aria-pressed={active}
                      onClick={() => handleToggleContact(contact.id)}
                      className="h-auto w-full justify-between gap-2.5 px-2.5 py-2 text-left font-normal"
                    >
                      <div className="flex min-w-0 flex-1 items-center gap-2.5">
                        <UserAvatar
                          id={contact.id}
                          name={name}
                          avatarUrl={contact.avatar}
                          size={34}
                        />
                        <div className="min-w-0 flex-1">
                          <p className="truncate text-sm font-medium">{name}</p>
                          {contact.phone ? (
                            <p className="truncate text-xs text-muted-foreground tabular-nums">
                              {contact.phone}
                            </p>
                          ) : null}
                        </div>
                      </div>
                      <span
                        className={`flex h-4 w-4 shrink-0 items-center justify-center rounded border ${
                          active
                            ? "border-primary bg-primary text-primary-foreground"
                            : "border-muted-foreground/40"
                        }`}
                        aria-hidden="true"
                      >
                        {active ? <Check className="h-3 w-3" /> : null}
                      </span>
                    </Button>
                  );
                })}
              </div>
            </ScrollArea>
          )}

          <div className="flex items-center justify-between gap-3 rounded-md border border-border px-3 py-2">
            <Label htmlFor="contact-include-phone" className="cursor-pointer text-xs font-medium">
              Gửi kèm số điện thoại
            </Label>
            <Switch
              id="contact-include-phone"
              checked={includePhone}
              onCheckedChange={handleToggleIncludePhone}
              disabled={sending}
            />
          </div>
        </div>

        <DialogFooter>
          <Button
            type="button"
            variant="outline"
            onClick={() => onOpenChange(false)}
            disabled={sending}
          >
            Hủy
          </Button>
          <Button
            type="button"
            disabled={selectedContacts.length === 0 || sending}
            onClick={() => void handleSend()}
          >
            {sending ? (
              <Loader2 className="h-4 w-4 animate-spin" aria-hidden="true" />
            ) : (
              <Send className="h-3.5 w-3.5" aria-hidden="true" />
            )}
            <span>
              {selectedContacts.length > 1
                ? `Gửi danh thiếp (${selectedContacts.length})`
                : "Gửi danh thiếp"}
            </span>
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

import { useEffect, useState, type SyntheticEvent } from "react";
import { MessageSquare, Search, UserCheck, UserPlus, X } from "lucide-react";
import {
  acceptFriend,
  addFriend,
  checkFriendStatus,
  formatIpcError,
  lookupPhone,
} from "@/shared/commands";
import {
  loadRecentSearches,
  recentPhoneSearchKey,
  recordRecentSearch,
  removeRecentSearch,
  type RecentPhoneSearch,
} from "@/shared/lib/recent-searches";
import { Alert, AlertDescription } from "@/shared/ui/alert";
import { Badge } from "@/shared/ui/badge";
import { Button } from "@/shared/ui/button";
import { Input } from "@/shared/ui/input";
import { UserAvatar } from "@/shared/ui/user-avatar";
import { Dialog, DialogContent, DialogHeader, DialogTitle } from "@/shared/ui/dialog";
import { useAuthStore, useChatStore, useContactsStore, useUIStore } from "@/stores";

export function PhoneLookupModal() {
  const phoneLookupOpen = useUIStore((s) => s.phoneLookupOpen);
  const setPhoneLookupOpen = useUIStore((s) => s.setPhoneLookupOpen);
  const setActiveSection = useUIStore((s) => s.setActiveSection);
  const setInChatSearchOpen = useUIStore((s) => s.setInChatSearchOpen);
  const selectThread = useChatStore((s) => s.selectThread);
  const phoneLookupLoading = useContactsStore((s) => s.phoneLookupLoading);
  const phoneLookupResult = useContactsStore((s) => s.phoneLookupResult);
  const phoneLookupError = useContactsStore((s) => s.phoneLookupError);
  const friendStatusByUid = useContactsStore((s) => s.friendStatusByUid);
  const currentUin = useAuthStore((s) => s.uin);
  const setPhoneLookupLoading = useContactsStore((s) => s.setPhoneLookupLoading);
  const setPhoneLookupError = useContactsStore((s) => s.setPhoneLookupError);
  const [phone, setPhone] = useState("");
  const storageKey = recentPhoneSearchKey(currentUin);
  const [recentPhones, setRecentPhones] = useState<RecentPhoneSearch[]>(() =>
    loadRecentSearches<RecentPhoneSearch>(storageKey),
  );

  const p = phoneLookupResult;
  const isSelf = Boolean(p && currentUin && p.user_id === currentUin);
  const friendStatus = p ? friendStatusByUid[p.user_id] : undefined;

  useEffect(() => {
    setRecentPhones(loadRecentSearches<RecentPhoneSearch>(storageKey));
  }, [storageKey]);

  useEffect(() => {
    if (!phoneLookupOpen || !p) return;
    setRecentPhones(
      recordRecentSearch(
        storageKey,
        {
          user_id: p.user_id,
          name: p.display_name || p.zalo_name,
          avatar: p.avatar,
          phone: p.phone,
        },
        (entry) => entry.user_id,
      ),
    );
  }, [phoneLookupOpen, p, storageKey]);

  useEffect(() => {
    if (!phoneLookupOpen || !p || isSelf || friendStatus) return;
    void checkFriendStatus(p.user_id);
  }, [phoneLookupOpen, p, isSelf, friendStatus]);

  if (!phoneLookupOpen) return null;

  const startLookup = () => {
    if (!phone.trim()) return;
    setPhoneLookupError(null);
    setPhoneLookupLoading(true);
    void lookupPhone(phone.trim()).catch((err) => {
      setPhoneLookupError(formatIpcError(err));
    });
  };

  const submit = (e: SyntheticEvent<HTMLFormElement>) => {
    e.preventDefault();
    startLookup();
  };

  return (
    <Dialog
      open={phoneLookupOpen}
      onOpenChange={(open) => {
        if (!open) {
          setPhoneLookupError(null);
          setPhoneLookupOpen(false);
        }
      }}
    >
      <DialogContent className="max-w-115 rounded-lg border border-border bg-card p-0 shadow-2xl">
        <DialogHeader className="flex h-13 flex-row items-center gap-2 rounded-t-lg border-b border-border bg-background px-4">
          <UserPlus className="h-5 w-5 text-muted-foreground" />
          <DialogTitle className="text-lg font-medium text-foreground">Thêm bạn</DialogTitle>
        </DialogHeader>

        <div className="flex flex-col gap-4 p-5">
          <form id="phone-lookup-form" onSubmit={submit} className="flex gap-2">
            <div className="flex h-10 items-center justify-center rounded-[6px] bg-canvas px-3 text-sm text-foreground">
              (+84)
            </div>
            <Input
              type="tel"
              aria-label="Số điện thoại"
              value={phone}
              onChange={(e) => setPhone(e.target.value)}
              placeholder="Số điện thoại"
              autoFocus
              className="h-10 flex-1 rounded-[6px] bg-canvas px-3 text-sm"
            />
          </form>

          {phoneLookupError ? (
            <Alert variant="destructive" className="border-destructive/30 bg-destructive/10">
              <AlertDescription>{phoneLookupError}</AlertDescription>
            </Alert>
          ) : null}

          {p ? (
            <div className="flex flex-col gap-3 rounded-lg border border-border bg-background p-3">
              <div className="flex items-center gap-3">
                <UserAvatar
                  id={p.user_id}
                  name={p.display_name || p.zalo_name}
                  avatarUrl={p.avatar}
                  size={46}
                />
                <div className="min-w-0 flex-1">
                  <div className="truncate text-base font-medium text-foreground">
                    {p.display_name || p.zalo_name}
                  </div>
                  <div className="text-sm text-muted-foreground">
                    {p.phone} · UID: {p.user_id}
                  </div>
                  {p.status ? (
                    <div className="truncate text-xs text-muted-foreground">{p.status}</div>
                  ) : null}
                </div>
              </div>
              <div className="flex items-center justify-end gap-2">
                {isSelf ? <Badge variant="secondary">Tài khoản của bạn</Badge> : null}
                {!isSelf && friendStatus === "Friend" ? (
                  <Badge variant="online">Đã kết bạn</Badge>
                ) : null}
                {!isSelf && friendStatus === "OutgoingPending" ? (
                  <Badge variant="secondary">Đã gửi lời mời</Badge>
                ) : null}
                <Button
                  type="button"
                  variant="secondary"
                  onClick={() => {
                    setActiveSection("chat");
                    setInChatSearchOpen(false);
                    selectThread(p.user_id);
                    setPhoneLookupOpen(false);
                  }}
                  className="h-8 rounded-[6px] px-4 text-sm font-medium"
                >
                  <MessageSquare className="h-3.5 w-3.5" aria-hidden="true" /> Nhắn tin
                </Button>
                {!isSelf && friendStatus === "IncomingPending" ? (
                  <Button
                    type="button"
                    variant="default"
                    onClick={() => void acceptFriend(p.user_id, p.display_name || p.zalo_name)}
                    className="h-8 rounded-[6px] px-4 text-sm font-medium"
                  >
                    <UserCheck className="h-3.5 w-3.5" aria-hidden="true" /> Đồng ý
                  </Button>
                ) : !isSelf && (friendStatus === "Stranger" || friendStatus === "Unknown") ? (
                  <Button
                    type="button"
                    variant="default"
                    onClick={() => void addFriend(p.user_id, p.display_name || p.zalo_name)}
                    className="h-8 rounded-[6px] px-4 text-sm font-medium"
                  >
                    <UserPlus className="h-3.5 w-3.5" aria-hidden="true" /> Kết bạn
                  </Button>
                ) : null}
              </div>
            </div>
          ) : recentPhones.length > 0 ? (
            <div className="flex flex-col gap-1.5">
              <span className="text-xs font-medium text-muted-foreground">Tìm kiếm gần đây</span>
              <div className="flex max-h-56 flex-col gap-0.5 overflow-y-auto">
                {recentPhones.map((item) => (
                  <div
                    key={item.user_id}
                    className="group/recent flex items-center gap-1 rounded-md pr-1 hover:bg-muted/60"
                  >
                    <Button
                      type="button"
                      variant="ghost"
                      onClick={() => {
                        const target = item.phone.trim();
                        if (!target) return;
                        setPhone(target);
                        setPhoneLookupError(null);
                        setPhoneLookupLoading(true);
                        void lookupPhone(target).catch((err) => {
                          setPhoneLookupError(formatIpcError(err));
                        });
                      }}
                      className="h-12 min-w-0 flex-1 justify-start gap-3 px-2 text-left font-normal hover:bg-transparent"
                    >
                      <UserAvatar
                        id={item.user_id}
                        name={item.name}
                        avatarUrl={item.avatar}
                        size={36}
                      />
                      <div className="min-w-0 flex-1">
                        <div className="truncate text-sm font-medium text-foreground">
                          {item.name}
                        </div>
                        <div className="truncate text-xs text-muted-foreground">{item.phone}</div>
                      </div>
                    </Button>
                    <Button
                      type="button"
                      variant="ghost"
                      size="icon-xs"
                      aria-label={`Xóa ${item.name} khỏi tìm kiếm gần đây`}
                      onClick={() =>
                        setRecentPhones(
                          removeRecentSearch(storageKey, item.user_id, (entry) => entry.user_id),
                        )
                      }
                      className="h-6 w-6 shrink-0 text-muted-foreground opacity-0 group-hover/recent:opacity-100 hover:text-foreground focus-visible:opacity-100"
                    >
                      <X className="h-3.5 w-3.5" aria-hidden="true" />
                    </Button>
                  </div>
                ))}
              </div>
            </div>
          ) : null}

          <div className="flex justify-end gap-2 pt-1">
            <Button
              type="button"
              variant="secondary"
              onClick={() => {
                setPhoneLookupError(null);
                setPhoneLookupOpen(false);
              }}
              className="h-9 rounded-[6px] px-6 text-sm font-medium"
            >
              Hủy
            </Button>
            <Button
              type="submit"
              form="phone-lookup-form"
              disabled={phoneLookupLoading}
              className="h-9 rounded-[6px] px-6 text-sm font-medium"
            >
              <Search className="h-3.5 w-3.5" aria-hidden="true" />
              {phoneLookupLoading ? "Đang tìm…" : "Tìm kiếm"}
            </Button>
          </div>
        </div>
      </DialogContent>
    </Dialog>
  );
}

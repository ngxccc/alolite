import { useEffect, useState } from "react";
import { ArrowUpDown, Pencil, Search, UserCheck, UserPlus, Users } from "lucide-react";
import {
  acceptFriend,
  addFriend,
  dismissRecommendation,
  getFriendRequests,
  rejectFriend,
  setContactAlias,
  undoFriend,
} from "@/shared/commands/contacts";
import { ContactAliasDialog } from "@/shared/ui/contact-alias-dialog";
import { Button } from "@/shared/ui/button";
import { Card } from "@/shared/ui/card";
import { Input } from "@/shared/ui/input";
import { PinOtpInput } from "@/shared/ui/pin-otp-input";
import { ScrollArea } from "@/shared/ui/scroll-area";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/shared/ui/select";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/shared/ui/dialog";
import { Tabs, TabsList, TabsTrigger } from "@/shared/ui/tabs";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/shared/ui/tooltip";
import { UserAvatar } from "@/shared/ui/user-avatar";
import { cn } from "cn";
import { foldVnSearch, matchesVnQuery } from "@/shared/utils/text";
import { verifyHiddenChatPin } from "@/shared/commands";
import type { IncomingFriendRequest, Thread } from "@/shared/types/ipc.generated";
import {
  useChatStore,
  useContactsStore,
  useMediaCacheStore,
  useSettingsStore,
  useUIStore,
  type ContactsSubTab,
} from "@/stores";

const CONTACT_TABS: {
  id: ContactsSubTab;
  label: string;
  icon: React.ComponentType<{ className?: string }>;
}[] = [
  { id: "friends", label: "Danh sách bạn bè", icon: UserCheck },
  { id: "groups", label: "Danh sách nhóm và cộng đồng", icon: Users },
  { id: "friend_requests", label: "Lời mời kết bạn", icon: UserPlus },
];

const TAB_HEADER: Record<ContactsSubTab, string> = {
  friends: "Danh sách bạn bè",
  groups: "Danh sách nhóm và cộng đồng",
  friend_requests: "Lời mời kết bạn",
};

const TAB_CAPTION: Record<ContactsSubTab, string> = {
  friends: "Bạn bè",
  groups: "Nhóm và cộng đồng",
  friend_requests: "Yêu cầu nhận được",
};

type SortKey = "name_asc" | "name_desc" | "recent";

function groupLetter(name: string): string {
  const folded = foldVnSearch(name.trim());
  const firstChar = folded.charAt(0).toUpperCase();
  if (!firstChar) return "#";
  return /[A-Z]/.test(firstChar) ? firstChar : "#";
}

export function ContactsView() {
  const sub = useContactsStore((s) => s.contactsSubTab);
  const contactsSearchQuery = useContactsStore((s) => s.contactsSearchQuery);
  const friendStatusMap = useContactsStore((s) => s.friendStatusByUid);
  const friendRequests = useContactsStore((s) => s.friendRequests);
  const contactAliases = useContactsStore((s) => s.contactAliases);

  useEffect(() => {
    if (sub === "friend_requests") {
      void getFriendRequests();
    }
  }, [sub]);
  const setContactsSubTab = useContactsStore((s) => s.setContactsSubTab);
  const setContactsSearchQuery = useContactsStore((s) => s.setContactsSearchQuery);
  const threads = useChatStore((s) => s.threads);
  const selectThread = useChatStore((s) => s.selectThread);
  const setPhoneLookupOpen = useUIStore((s) => s.setPhoneLookupOpen);
  const setActiveSection = useUIStore((s) => s.setActiveSection);
  const setInChatSearchOpen = useUIStore((s) => s.setInChatSearchOpen);
  const mediaCache = useMediaCacheStore((s) => s.mediaCache);
  const settings = useSettingsStore((s) => s.settings);

  const [pendingThreadId, setPendingThreadId] = useState<string | null>(null);
  const [pinInput, setPinInput] = useState("");
  const [pinError, setPinError] = useState<string | null>(null);
  const [aliasTargetId, setAliasTargetId] = useState<string | null>(null);

  const openThread = (threadId: string) => {
    const isHidden = settings?.hidden_threads.includes(threadId);
    if (isHidden && settings?.hidden_chat_pin_configured) {
      setPendingThreadId(threadId);
      setPinInput("");
      setPinError(null);
      return;
    }
    setActiveSection("chat");
    setInChatSearchOpen(false);
    selectThread(threadId);
  };

  const handleConfirmPin = async () => {
    if (!pendingThreadId) return;
    try {
      await verifyHiddenChatPin(pinInput.trim());
    } catch {
      setPinError("Mã PIN không đúng.");
      return;
    }
    const targetId = pendingThreadId;
    setPendingThreadId(null);
    setPinInput("");
    setPinError(null);
    setActiveSection("chat");
    setInChatSearchOpen(false);
    selectThread(targetId);
  };

  const [localSearch, setLocalSearch] = useState("");
  const [userSortKey, setUserSortKey] = useState<SortKey | null>(null);

  const sortKey: SortKey = userSortKey ?? (sub === "groups" ? "recent" : "name_asc");

  const rawItems = threads.filter((t) => {
    if (sub === "friend_requests") {
      return !t.is_group && friendStatusMap[t.id] === "IncomingPending";
    }
    if (sub === "groups") {
      return t.is_group && !t.name.includes("Cloud của tôi");
    }
    return (
      !t.is_group &&
      !t.name.includes("Cloud của tôi") &&
      friendStatusMap[t.id] !== "IncomingPending"
    );
  });

  const searchQuery = (localSearch || contactsSearchQuery).trim();
  const searched = searchQuery
    ? rawItems.filter((t) => matchesVnQuery(t.name, searchQuery))
    : rawItems;
  const sorted = [...searched].sort((a, b) => {
    if (sortKey === "name_asc") return foldVnSearch(a.name).localeCompare(foldVnSearch(b.name));
    if (sortKey === "name_desc") return foldVnSearch(b.name).localeCompare(foldVnSearch(a.name));
    return b.presentation.last_message_ts - a.presentation.last_message_ts;
  });

  const filteredRequests = searchQuery
    ? friendRequests.filter((r) => matchesVnQuery(r.display_name || r.zalo_name, searchQuery))
    : friendRequests;

  const aliasTarget = aliasTargetId ? (threads.find((t) => t.id === aliasTargetId) ?? null) : null;

  const headerIcon = (() => {
    const tab = CONTACT_TABS.find((t) => t.id === sub);
    if (!tab) return null;
    const Icon = tab.icon;
    return <Icon className="h-4.5 w-4.5 text-muted-foreground" />;
  })();

  return (
    <div className="flex min-h-0 min-w-0 flex-1">
      <aside className="flex h-full w-86.25 shrink-0 flex-col border-r border-border bg-background">
        <div className="flex h-16 shrink-0 items-center gap-1.5 px-3">
          <div className="relative flex flex-1 items-center">
            <Search
              className="pointer-events-none absolute left-2.5 h-3.5 w-3.5 text-muted-foreground"
              aria-hidden="true"
            />
            <Input
              value={contactsSearchQuery}
              onChange={(e) => setContactsSearchQuery(e.target.value)}
              placeholder="Tìm kiếm"
              className="h-8 rounded-[5px] bg-canvas pr-2.5 pl-8 text-sm"
            />
          </div>
          <Tooltip>
            <TooltipTrigger
              render={
                <Button
                  type="button"
                  variant="ghost"
                  size="icon"
                  aria-label="Thêm bạn"
                  onClick={() => setPhoneLookupOpen(true)}
                  className="flex h-8 w-8 items-center justify-center rounded-lg text-muted-foreground transition-colors hover:bg-foreground/5 hover:text-foreground"
                >
                  <UserPlus className="h-5 w-5" aria-hidden="true" />
                </Button>
              }
            />
            <TooltipContent>Thêm bạn</TooltipContent>
          </Tooltip>
        </div>

        <Tabs
          orientation="vertical"
          value={sub}
          onValueChange={(value) => {
            setContactsSubTab(value as ContactsSubTab);
            setLocalSearch("");
            setUserSortKey(null);
          }}
          className="flex-col px-2 py-1"
        >
          <TabsList variant="line" className="w-full gap-0.5 p-0">
            {CONTACT_TABS.map((tab) => {
              const Icon = tab.icon;
              const active = sub === tab.id;
              return (
                <TabsTrigger
                  key={tab.id}
                  value={tab.id}
                  className="h-12 flex-none gap-3 rounded-[6px] px-3 text-sm font-normal text-foreground after:hidden hover:bg-foreground/5 data-active:bg-accent data-active:text-foreground"
                >
                  <Icon
                    className={cn(
                      "h-5 w-5 shrink-0",
                      active ? "text-foreground" : "text-muted-foreground",
                    )}
                  />
                  <span className="truncate">{tab.label}</span>
                </TabsTrigger>
              );
            })}
          </TabsList>
        </Tabs>
      </aside>

      <main className="flex min-w-0 flex-1 flex-col bg-canvas">
        <header className="flex h-13 shrink-0 items-center gap-2.5 border-b border-border bg-background px-4">
          {headerIcon}
          <span className="text-base font-medium text-foreground">{TAB_HEADER[sub]}</span>
        </header>

        <ScrollArea className="min-h-0 flex-1">
          <div className="px-4 py-3">
            {sub === "friend_requests" ? (
              <FriendRequestsPanel items={filteredRequests} mediaCache={mediaCache} />
            ) : (
              <ContactListPanel
                sub={sub}
                items={sorted}
                mediaCache={mediaCache}
                localSearch={localSearch}
                onSearch={setLocalSearch}
                sortKey={sortKey}
                onSort={setUserSortKey}
                onSelectThread={openThread}
                friendStatusMap={friendStatusMap}
                onEditAlias={(t) => setAliasTargetId(t.id)}
              />
            )}
          </div>
        </ScrollArea>
      </main>
      <Dialog
        open={Boolean(pendingThreadId)}
        onOpenChange={(open) => {
          if (!open) {
            setPendingThreadId(null);
            setPinInput("");
            setPinError(null);
          }
        }}
      >
        <DialogContent className="sm:max-w-sm">
          <DialogHeader>
            <DialogTitle>Nhập mã PIN để mở trò chuyện</DialogTitle>
            <DialogDescription>
              Hội thoại này đang được ẩn. Nhập mã PIN 4 chữ số để tiếp tục.
            </DialogDescription>
          </DialogHeader>
          <div className="flex flex-col items-center gap-2 py-2">
            <PinOtpInput
              value={pinInput}
              invalid={Boolean(pinError)}
              autoFocus
              onChange={(value) => {
                setPinInput(value);
                setPinError(null);
              }}
              onSubmit={() => void handleConfirmPin()}
            />
            {pinError && <p className="text-center text-xs text-destructive">{pinError}</p>}
          </div>
          <DialogFooter>
            <Button
              variant="outline"
              onClick={() => {
                setPendingThreadId(null);
                setPinInput("");
                setPinError(null);
              }}
            >
              Hủy
            </Button>
            <Button onClick={() => void handleConfirmPin()}>Xác nhận</Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
      {aliasTarget && (
        <ContactAliasDialog
          open={Boolean(aliasTarget)}
          onOpenChange={(open) => {
            if (!open) setAliasTargetId(null);
          }}
          friendId={aliasTarget.id}
          displayName={aliasTarget.name || aliasTarget.id}
          currentAlias={contactAliases[aliasTarget.id] ?? ""}
          onSave={setContactAlias}
        />
      )}
    </div>
  );
}

interface ContactListPanelProps {
  sub: ContactsSubTab;
  items: Thread[];
  mediaCache: Record<string, string | undefined>;
  localSearch: string;
  onSearch: (q: string) => void;
  sortKey: SortKey;
  onSort: (k: SortKey) => void;
  friendStatusMap: Record<string, string | undefined>;
  onSelectThread: (threadId: string) => void;
  onEditAlias: (thread: Thread) => void;
}

function ContactListPanel({
  sub,
  items,
  mediaCache,
  localSearch,
  onSearch,
  sortKey,
  onSort,
  friendStatusMap,
  onSelectThread,
  onEditAlias,
}: ContactListPanelProps) {
  const isGroups = sub === "groups";
  const captionLabel = TAB_CAPTION[sub];

  const sections: { letter: string; rows: Thread[] }[] = [];
  if (!isGroups) {
    const map = new Map<string, Thread[]>();
    for (const item of items) {
      const letter = groupLetter(item.name);
      let list = map.get(letter);
      if (!list) {
        list = [];
        map.set(letter, list);
      }
      list.push(item);
    }
    for (const [letter, rows] of [...map.entries()].sort((a, b) => a[0].localeCompare(b[0]))) {
      sections.push({ letter, rows });
    }
  }

  return (
    <>
      <div className="mb-3 text-sm font-medium text-foreground">
        {captionLabel} ({items.length})
      </div>

      <div className="rounded-lg bg-card">
        <div className="flex items-center gap-2 px-3 py-2.5">
          <div className="relative flex flex-1 items-center">
            <Search
              className="pointer-events-none absolute left-2.5 h-3.5 w-3.5 text-muted-foreground"
              aria-hidden="true"
            />
            <Input
              value={localSearch}
              onChange={(e) => onSearch(e.target.value)}
              placeholder={isGroups ? "Tìm kiếm..." : "Tìm bạn"}
              className="h-8 rounded-[5px] bg-canvas pr-2.5 pl-8 text-sm"
            />
          </div>
          <Select
            value={sortKey}
            items={
              isGroups
                ? [
                    { value: "recent", label: "Cập nhật gần nhất" },
                    { value: "name_asc", label: "Tên (A-Z)" },
                    { value: "name_desc", label: "Tên (Z-A)" },
                  ]
                : [
                    { value: "name_asc", label: "Tên (A-Z)" },
                    { value: "name_desc", label: "Tên (Z-A)" },
                  ]
            }
            onValueChange={(v) => v && onSort(v)}
          >
            <SelectTrigger className="h-8 w-auto min-w-35 gap-1.5 border-border bg-canvas px-2.5 text-sm">
              <ArrowUpDown className="h-3.5 w-3.5 shrink-0 text-muted-foreground" />
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {isGroups ? (
                <>
                  <SelectItem value="recent">Cập nhật gần nhất</SelectItem>
                  <SelectItem value="name_asc">Tên (A-Z)</SelectItem>
                  <SelectItem value="name_desc">Tên (Z-A)</SelectItem>
                </>
              ) : (
                <>
                  <SelectItem value="name_asc">Tên (A-Z)</SelectItem>
                  <SelectItem value="name_desc">Tên (Z-A)</SelectItem>
                </>
              )}
            </SelectContent>
          </Select>
        </div>

        {items.length === 0 ? (
          <div className="px-4 py-8 text-center text-sm text-muted-foreground">
            Không có mục nào phù hợp
          </div>
        ) : isGroups ? (
          items.map((t) => (
            <GroupRow
              key={t.id}
              thread={t}
              mediaCache={mediaCache}
              onSelectThread={onSelectThread}
            />
          ))
        ) : (
          sections.map(({ letter, rows }) => (
            <div key={letter}>
              <div className="px-4 pt-3 pb-1 text-base font-medium text-foreground">{letter}</div>
              {rows.map((t) => (
                <FriendRow
                  key={t.id}
                  thread={t}
                  mediaCache={mediaCache}
                  canEditAlias={friendStatusMap[t.id] !== "Stranger"}
                  onSelectThread={onSelectThread}
                  onEditAlias={onEditAlias}
                />
              ))}
            </div>
          ))
        )}
      </div>
    </>
  );
}

interface RowProps {
  thread: Thread;
  mediaCache: Record<string, string | undefined>;
  onSelectThread: (threadId: string) => void;
}

function FriendRow({
  thread,
  mediaCache,
  canEditAlias,
  onSelectThread,
  onEditAlias,
}: RowProps & { canEditAlias: boolean; onEditAlias: (thread: Thread) => void }) {
  return (
    <div className="group flex h-14 w-full items-center gap-1 pr-2 hover:bg-foreground/5">
      <Button
        type="button"
        variant="ghost"
        onClick={() => onSelectThread(thread.id)}
        className="flex h-14 min-w-0 flex-1 justify-start gap-3 rounded-none px-4 text-left font-normal hover:bg-transparent"
      >
        <UserAvatar
          id={thread.id}
          name={thread.name}
          avatarUrl={thread.avatar}
          isGroup={false}
          size={40}
          mediaCache={mediaCache}
        />
        <span className="min-w-0 flex-1 truncate text-base font-medium text-foreground">
          {thread.name}
        </span>
      </Button>
      {canEditAlias && (
        <Button
          type="button"
          variant="ghost"
          size="icon-sm"
          aria-label={`Đặt biệt danh cho ${thread.name || thread.id}`}
          onClick={() => onEditAlias(thread)}
          className="h-8 w-8 shrink-0 text-muted-foreground opacity-0 transition-opacity group-focus-within:opacity-100 group-hover:opacity-100 hover:text-foreground focus-visible:opacity-100"
        >
          <Pencil className="h-4 w-4" aria-hidden="true" />
        </Button>
      )}
    </div>
  );
}

function GroupRow({ thread, mediaCache, onSelectThread }: RowProps) {
  const memberCount = thread.presentation.member_count;
  return (
    <Button
      type="button"
      variant="ghost"
      onClick={() => onSelectThread(thread.id)}
      className="group flex h-15 w-full justify-start gap-3 rounded-none px-4 text-left font-normal hover:bg-foreground/5"
    >
      <UserAvatar
        id={thread.id}
        name={thread.name}
        avatarUrl={thread.avatar}
        isGroup
        memberCount={memberCount ?? undefined}
        size={40}
        mediaCache={mediaCache}
      />
      <div className="min-w-0 flex-1">
        <div className="truncate text-base font-medium text-foreground">{thread.name}</div>
        {memberCount != null && (
          <div className="text-xs text-muted-foreground">{memberCount} thành viên</div>
        )}
      </div>
    </Button>
  );
}

interface FriendRequestsPanelProps {
  items: IncomingFriendRequest[];
  mediaCache: Record<string, string | undefined>;
}

function FriendRequestsPanel({ items, mediaCache }: FriendRequestsPanelProps) {
  const incoming = items.filter((r) => r.recomm_type === 2);
  const outgoing = items.filter((r) => r.recomm_type === 3);
  const recommendations = items.filter((r) => r.recomm_type === 1);

  return (
    <>
      <div className="mb-3 text-sm font-medium text-foreground">
        Yêu cầu nhận được ({incoming.length})
      </div>
      {incoming.length === 0 ? (
        <div className="rounded-lg bg-card px-4 py-8 text-center text-sm text-muted-foreground">
          Không có lời mời kết bạn nào
        </div>
      ) : (
        <div className="grid grid-cols-[repeat(auto-fill,minmax(280px,1fr))] gap-3">
          {incoming.map((r) => (
            <FriendRequestCard
              key={r.user_id}
              request={r}
              mediaCache={mediaCache}
              kind="incoming"
            />
          ))}
        </div>
      )}

      {outgoing.length > 0 && (
        <>
          <div className="mt-6 mb-3 text-sm font-medium text-foreground">
            Lời mời đã gửi ({outgoing.length})
          </div>
          <div className="grid grid-cols-[repeat(auto-fill,minmax(280px,1fr))] gap-3">
            {outgoing.map((r) => (
              <FriendRequestCard
                key={r.user_id}
                request={r}
                mediaCache={mediaCache}
                kind="outgoing"
              />
            ))}
          </div>
        </>
      )}

      {recommendations.length > 0 && (
        <>
          <div className="mt-6 mb-3 text-sm font-medium text-foreground">
            Gợi ý kết bạn ({recommendations.length})
          </div>
          <div className="grid grid-cols-[repeat(auto-fill,minmax(280px,1fr))] gap-3">
            {recommendations.map((r) => (
              <FriendRequestCard
                key={r.user_id}
                request={r}
                mediaCache={mediaCache}
                kind="recommendation"
              />
            ))}
          </div>
        </>
      )}
    </>
  );
}

interface FriendRequestCardProps {
  request: IncomingFriendRequest;
  mediaCache: Record<string, string | undefined>;
  kind: "incoming" | "outgoing" | "recommendation";
}

function formatRequestTime(
  createdAt: number,
  kind: "incoming" | "outgoing" | "recommendation",
): string {
  if (!createdAt || createdAt <= 0) {
    return kind === "outgoing" ? "Bạn đã gửi lời mời" : "Gần đây";
  }
  const ms = createdAt < 1_000_000_000_000 ? createdAt * 1000 : createdAt;
  return new Date(ms).toLocaleDateString("vi-VN");
}

function FriendRequestCard({ request, mediaCache, kind }: FriendRequestCardProps) {
  const displayName = request.display_name || request.zalo_name || request.user_id;
  const timeLabel = formatRequestTime(request.created_at, kind);
  const message =
    request.message.trim() ||
    (kind === "recommendation"
      ? "Có thể bạn quen"
      : kind === "outgoing"
        ? "Đã gửi lời mời kết bạn"
        : `Xin chào, mình là ${displayName}. Kết bạn với mình nhé!`);

  return (
    <Card className="w-full gap-0 p-3">
      <div className="mb-2 flex items-start gap-3">
        <UserAvatar
          id={request.user_id}
          name={displayName}
          avatarUrl={request.avatar}
          isGroup={false}
          size={40}
          mediaCache={mediaCache}
        />
        <div className="min-w-0 flex-1">
          <div className="text-base font-medium text-foreground">{displayName}</div>
          <div className="text-sm text-muted-foreground">{timeLabel}</div>
        </div>
      </div>

      <div className="mb-3 min-h-15 rounded-md border border-border bg-canvas px-3 py-2 text-sm text-muted-foreground">
        {message}
      </div>

      <div className="flex gap-2">
        {kind === "recommendation" ? (
          <>
            <Button
              variant="secondary"
              className="h-8 flex-1"
              onClick={() => void dismissRecommendation(request.user_id)}
            >
              Bỏ qua
            </Button>
            <Button
              variant="default"
              className="h-8 flex-1"
              onClick={() => void addFriend(request.user_id, displayName)}
            >
              Kết bạn
            </Button>
          </>
        ) : kind === "outgoing" ? (
          <Button
            variant="secondary"
            className="h-8 flex-1"
            onClick={() => void undoFriend(request.user_id, displayName)}
          >
            Thu hồi
          </Button>
        ) : (
          <>
            <Button
              variant="secondary"
              className="h-8 flex-1"
              onClick={() => void rejectFriend(request.user_id, displayName)}
            >
              Từ chối
            </Button>
            <Button
              variant="default"
              className="h-8 flex-1"
              onClick={() => void acceptFriend(request.user_id, displayName)}
            >
              Đồng ý
            </Button>
          </>
        )}
      </div>
    </Card>
  );
}

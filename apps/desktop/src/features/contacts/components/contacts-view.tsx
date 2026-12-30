import { useEffect, useState } from "react";
import { UserCheck, UserPlus, Users } from "lucide-react";
import { getIpcClient } from "@/shared/api/ipc";
import { ContactAliasDialog } from "@/shared/ui/contact-alias-dialog";
import { Button } from "@/shared/ui/button";
import { HiddenChatPinDialog } from "@/shared/ui/hidden-chat-pin-dialog";
import { ScrollArea } from "@/shared/ui/scroll-area";
import { Tabs, TabsList, TabsTrigger } from "@/shared/ui/tabs";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/shared/ui/tooltip";
import { cn } from "cn";
import { foldVnSearch, matchesVnQuery } from "@/shared/utils/text";
import { isCloudThread, isThreadHidden } from "@/shared/domain/threads";
import {
  useChatStore,
  useContactsStore,
  useSettingsStore,
  useUIStore,
  type ContactsSubTab,
} from "@/stores";
import { ContactListPanel } from "./contacts-view/contact-list-panel";
import { FriendRequestsPanel } from "./contacts-view/friend-requests-panel";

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

type SortKey = "name_asc" | "name_desc" | "recent";

export function ContactsView() {
  const sub = useContactsStore((s) => s.contactsSubTab);
  const contactsSearchQuery = useContactsStore((s) => s.contactsSearchQuery);
  const friendStatusMap = useContactsStore((s) => s.friendStatusByUid);
  const friendRequests = useContactsStore((s) => s.friendRequests);
  const contactAliases = useContactsStore((s) => s.contactAliases);

  useEffect(() => {
    if (sub === "friend_requests") {
      void getIpcClient().getFriendRequests();
    }
  }, [sub]);
  const setContactsSubTab = useContactsStore((s) => s.setContactsSubTab);
  const setContactsSearchQuery = useContactsStore((s) => s.setContactsSearchQuery);
  const threads = useChatStore((s) => s.threads);
  const selectThread = useChatStore((s) => s.selectThread);
  const requestSidebarSearchFocus = useUIStore((s) => s.requestSidebarSearchFocus);
  const setActiveSection = useUIStore((s) => s.setActiveSection);
  const setInChatSearchOpen = useUIStore((s) => s.setInChatSearchOpen);
  const setProfileModalUser = useUIStore((s) => s.setProfileModalUser);
  const settings = useSettingsStore((s) => s.settings);

  const [pendingThreadId, setPendingThreadId] = useState<string | null>(null);
  const [aliasTargetId, setAliasTargetId] = useState<string | null>(null);
  const [userSortKey, setUserSortKey] = useState<SortKey | null>(null);

  const openThread = (threadId: string) => {
    const matched = threads.find((t) => t.id === threadId);
    const isHidden = matched
      ? isThreadHidden(matched, settings)
      : Boolean(settings?.hidden_threads.includes(threadId));
    if (isHidden && settings?.hidden_chat_pin_configured) {
      setPendingThreadId(threadId);
      return;
    }
    setActiveSection("chat");
    setInChatSearchOpen(false);
    selectThread(threadId);
  };

  const sortKey: SortKey = userSortKey ?? (sub === "groups" ? "recent" : "name_asc");

  const rawItems = threads.filter((t) => {
    if (sub === "friend_requests") {
      return !t.is_group && friendStatusMap[t.id] === "IncomingPending";
    }
    if (sub === "groups") {
      return t.is_group && !isCloudThread(t);
    }
    return !t.is_group && !isCloudThread(t) && friendStatusMap[t.id] !== "IncomingPending";
  });

  const searchQuery = contactsSearchQuery.trim();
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
      <aside className="flex h-full w-75 shrink-0 flex-col border-r border-border bg-sidebar">
        <Tabs
          orientation="vertical"
          value={sub}
          onValueChange={(value) => {
            setContactsSubTab(value as ContactsSubTab);
            setUserSortKey(null);
          }}
          className="flex-col px-2 py-3"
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
        <header className="flex h-16 shrink-0 items-center justify-between gap-2.5 border-b border-border bg-background px-4">
          <div className="flex items-center gap-2.5">
            {headerIcon}
            <span className="text-base font-medium text-foreground">{TAB_HEADER[sub]}</span>
          </div>
          <Tooltip>
            <TooltipTrigger
              render={
                <Button
                  type="button"
                  variant="ghost"
                  size="icon"
                  aria-label="Thêm bạn"
                  onClick={() => {
                    setActiveSection("chat");
                    requestSidebarSearchFocus();
                  }}
                  className="flex h-8 w-8 items-center justify-center rounded-lg text-muted-foreground transition-colors hover:bg-foreground/5 hover:text-foreground"
                >
                  <UserPlus className="h-5 w-5" aria-hidden="true" />
                </Button>
              }
            />
            <TooltipContent>Thêm bạn</TooltipContent>
          </Tooltip>
        </header>

        <ScrollArea className="min-h-0 flex-1">
          <div className="px-4 py-3">
            {sub === "friend_requests" ? (
              <FriendRequestsPanel
                items={filteredRequests}
                searchQuery={contactsSearchQuery}
                onSearchChange={setContactsSearchQuery}
                onOpenProfile={(req) =>
                  setProfileModalUser({
                    userId: req.user_id,
                    name: req.display_name || req.zalo_name || req.user_id,
                    avatar: req.avatar || undefined,
                  })
                }
              />
            ) : (
              <ContactListPanel
                sub={sub}
                items={sorted}
                searchQuery={contactsSearchQuery}
                onSearchChange={setContactsSearchQuery}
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
      <HiddenChatPinDialog
        mode={pendingThreadId ? "verify_open" : null}
        onOpenChange={(open) => {
          if (!open) setPendingThreadId(null);
        }}
        onSuccess={() => {
          const targetId = pendingThreadId;
          setPendingThreadId(null);
          if (!targetId) return;
          setActiveSection("chat");
          setInChatSearchOpen(false);
          selectThread(targetId);
        }}
      />
      {aliasTarget && (
        <ContactAliasDialog
          open={Boolean(aliasTarget)}
          onOpenChange={(open) => {
            if (!open) setAliasTargetId(null);
          }}
          friendId={aliasTarget.id}
          displayName={aliasTarget.name || aliasTarget.id}
          currentAlias={contactAliases[aliasTarget.id] ?? ""}
          onSave={(friendId, alias) => getIpcClient().setContactAlias(friendId, alias)}
        />
      )}
    </div>
  );
}

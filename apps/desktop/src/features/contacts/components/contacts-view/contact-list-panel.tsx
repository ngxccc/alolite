import { ArrowUpDown, Pencil, Search } from "lucide-react";
import { Button } from "@/shared/ui/button";
import { Input } from "@/shared/ui/input";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/shared/ui/select";
import { UserAvatar } from "@/shared/ui/user-avatar";
import { foldVnSearch } from "@/shared/utils/text";
import type { Thread } from "@/shared/types/ipc.generated";
import type { ContactsSubTab } from "@/stores";

const TAB_CAPTION: Record<ContactsSubTab, string> = {
  friends: "Bạn bè",
  groups: "Nhóm và cộng đồng",
  friend_requests: "Yêu cầu nhận được",
};

function groupLetter(name: string): string {
  const folded = foldVnSearch(name.trim());
  const firstChar = folded.charAt(0).toUpperCase();
  if (!firstChar) return "#";
  return /[A-Z]/.test(firstChar) ? firstChar : "#";
}

interface ContactListPanelProps {
  sub: ContactsSubTab;
  items: Thread[];
  searchQuery: string;
  onSearchChange: (q: string) => void;
  sortKey: "name_asc" | "name_desc" | "recent";
  onSort: (k: "name_asc" | "name_desc" | "recent") => void;
  friendStatusMap: Record<string, string | undefined>;
  onSelectThread: (threadId: string) => void;
  onEditAlias: (thread: Thread) => void;
}

export function ContactListPanel({
  sub,
  items,
  searchQuery,
  onSearchChange,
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
        <div className="flex items-center justify-between gap-2 px-3 py-2.5">
          <div className="relative flex max-w-xs flex-1 items-center">
            <Search
              className="pointer-events-none absolute left-2.5 h-3.5 w-3.5 text-muted-foreground"
              aria-hidden="true"
            />
            <Input
              aria-label={isGroups ? "Tìm kiếm nhóm và cộng đồng" : "Tìm kiếm bạn bè"}
              value={searchQuery}
              onChange={(e) => onSearchChange(e.target.value)}
              placeholder={isGroups ? "Tìm kiếm nhóm…" : "Tìm bạn…"}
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
          items.map((t) => <GroupRow key={t.id} thread={t} onSelectThread={onSelectThread} />)
        ) : (
          sections.map(({ letter, rows }) => (
            <div key={letter}>
              <div className="px-4 pt-3 pb-1 text-base font-medium text-foreground">{letter}</div>
              {rows.map((t) => (
                <FriendRow
                  key={t.id}
                  thread={t}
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
  onSelectThread: (threadId: string) => void;
}

function FriendRow({
  thread,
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

function GroupRow({ thread, onSelectThread }: RowProps) {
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

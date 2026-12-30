import { Search } from "lucide-react";
import { getIpcClient } from "@/shared/api/ipc";
import { Button } from "@/shared/ui/button";
import { Card } from "@/shared/ui/card";
import { Input } from "@/shared/ui/input";
import { UserAvatar } from "@/shared/ui/user-avatar";
import type { IncomingFriendRequest } from "@/shared/types/ipc.generated";

interface FriendRequestsPanelProps {
  items: IncomingFriendRequest[];
  searchQuery: string;
  onSearchChange: (q: string) => void;
  onOpenProfile: (req: IncomingFriendRequest) => void;
}

export function FriendRequestsPanel({
  items,
  searchQuery,
  onSearchChange,
  onOpenProfile,
}: FriendRequestsPanelProps) {
  const incoming = items.filter((r) => r.recomm_type === 2);
  const outgoing = items.filter((r) => r.recomm_type === 3);
  const recommendations = items.filter((r) => r.recomm_type === 1);

  return (
    <>
      <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
        <div className="text-sm font-medium text-foreground">
          Yêu cầu nhận được ({incoming.length})
        </div>
        <div className="relative flex w-64 max-w-full items-center">
          <Search
            className="pointer-events-none absolute left-2.5 h-3.5 w-3.5 text-muted-foreground"
            aria-hidden="true"
          />
          <Input
            aria-label="Tìm kiếm lời mời kết bạn"
            value={searchQuery}
            onChange={(e) => onSearchChange(e.target.value)}
            placeholder="Tìm theo tên…"
            className="h-8 rounded-[5px] bg-card pr-2.5 pl-8 text-sm"
          />
        </div>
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
              kind="incoming"
              onOpenProfile={onOpenProfile}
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
                kind="outgoing"
                onOpenProfile={onOpenProfile}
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
                kind="recommendation"
                onOpenProfile={onOpenProfile}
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
  kind: "incoming" | "outgoing" | "recommendation";
  onOpenProfile: (req: IncomingFriendRequest) => void;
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

function FriendRequestCard({ request, kind, onOpenProfile }: FriendRequestCardProps) {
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
      <Button
        type="button"
        variant="ghost"
        aria-label={`Xem thông tin tài khoản ${displayName}`}
        onClick={() => onOpenProfile(request)}
        className="mb-2 flex h-auto w-full items-start justify-start gap-3 rounded-md p-1 text-left font-normal hover:bg-accent/60"
      >
        <UserAvatar
          id={request.user_id}
          name={displayName}
          avatarUrl={request.avatar}
          isGroup={false}
          size={40}
        />
        <div className="min-w-0 flex-1">
          <div className="truncate text-base font-medium text-foreground">{displayName}</div>
          <div className="text-sm text-muted-foreground">{timeLabel}</div>
        </div>
      </Button>

      <div className="mb-3 min-h-15 rounded-md border border-border bg-canvas px-3 py-2 text-sm text-muted-foreground">
        {message}
      </div>

      <div className="flex gap-2">
        {kind === "recommendation" ? (
          <>
            <Button
              variant="secondary"
              className="h-8 flex-1"
              onClick={() => void getIpcClient().dismissRecommendation(request.user_id)}
            >
              Bỏ qua
            </Button>
            <Button
              variant="default"
              className="h-8 flex-1"
              onClick={() => void getIpcClient().addFriend(request.user_id, displayName)}
            >
              Kết bạn
            </Button>
          </>
        ) : kind === "outgoing" ? (
          <Button
            variant="secondary"
            className="h-8 flex-1"
            onClick={() => void getIpcClient().undoFriend(request.user_id, displayName)}
          >
            Thu hồi
          </Button>
        ) : (
          <>
            <Button
              variant="secondary"
              className="h-8 flex-1"
              onClick={() => void getIpcClient().rejectFriend(request.user_id, displayName)}
            >
              Từ chối
            </Button>
            <Button
              variant="default"
              className="h-8 flex-1"
              onClick={() => void getIpcClient().acceptFriend(request.user_id, displayName)}
            >
              Đồng ý
            </Button>
          </>
        )}
      </div>
    </Card>
  );
}

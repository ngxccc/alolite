import {
  AlertTriangle,
  Ban,
  ChevronRight,
  Contact,
  Loader2,
  MessageCircle,
  Pencil,
  Trash2,
  UserPlus,
  Users,
} from "lucide-react";
import type { UserProfileDetail } from "@/shared/commands";
import { Button } from "@/shared/ui/button";
import { ScrollArea } from "@/shared/ui/scroll-area";
import { UserAvatar } from "@/shared/ui/user-avatar";
import { FeedPhotoThumb } from "./feed-photo-thumb";

function formatGenderLabel(gender: number): string {
  if (gender === 0) return "Nam";
  if (gender === 1) return "Nữ";
  return "Chưa cập nhật";
}

function formatPhoneNumberDisplay(raw: string): string {
  const trimmed = raw.trim();
  if (!trimmed) return "••••••••••";
  const digits = trimmed.replace(/\D/g, "");
  if (digits.startsWith("84") && digits.length === 11) {
    return `+84 ${digits.slice(2, 5)} ${digits.slice(5, 8)} ${digits.slice(8)}`;
  }
  if (digits.startsWith("0") && digits.length === 10) {
    return `+84 ${digits.slice(1, 4)} ${digits.slice(4, 7)} ${digits.slice(7)}`;
  }
  return trimmed;
}

export function ProfileBodyView({
  userId,
  displayName,
  baseName,
  currentAlias,
  avatarUrl,
  fullAvatarUrl,
  coverUrl,
  profile,
  loading,
  error,
  isSelf,
  knownFriend,
  isBlocked,
  addingFriend,
  busyAction,
  allFeedPhotos,
  feedPhotos,
  photosExpanded,
  mutualGroupsCount,
  onTogglePhotosExpanded,
  onOpenFullImage,
  onOpenViewerPhoto,
  onOpenAlias,
  onStartEdit,
  onMessage,
  onAddFriend,
  onOpenMutualGroups,
  onOpenShare,
  onToggleBlock,
  onOpenReport,
  onOpenConfirmRemove,
}: {
  userId: string;
  displayName: string;
  baseName: string;
  currentAlias: string;
  avatarUrl: string;
  fullAvatarUrl: string;
  coverUrl: string;
  profile: UserProfileDetail | null;
  loading: boolean;
  error: string | null;
  isSelf: boolean;
  knownFriend: boolean;
  isBlocked: boolean;
  addingFriend: boolean;
  busyAction: "block" | "remove" | "share" | "report" | null;
  allFeedPhotos: readonly string[];
  feedPhotos: readonly string[];
  photosExpanded: boolean;
  mutualGroupsCount: number;
  onTogglePhotosExpanded: () => void;
  onOpenFullImage: (url: string, title: string, keyPrefix: string) => void;
  onOpenViewerPhoto: (texKey: string, fullUrl: string) => void;
  onOpenAlias: () => void;
  onStartEdit: () => void;
  onMessage: () => void;
  onAddFriend: () => void;
  onOpenMutualGroups: () => void;
  onOpenShare: () => void;
  onToggleBlock: () => void;
  onOpenReport: () => void;
  onOpenConfirmRemove: () => void;
}) {
  return (
    <ScrollArea className="max-h-[78vh]">
      <div className="flex flex-col pb-3">
        {coverUrl ? (
          <Button
            type="button"
            variant="ghost"
            aria-label="Xem ảnh bìa"
            onClick={() => onOpenFullImage(coverUrl, `Ảnh bìa - ${displayName}`, "cover")}
            className="relative h-28 w-full cursor-zoom-in overflow-hidden rounded-none bg-muted p-0 hover:bg-muted"
          >
            <img
              src={coverUrl}
              alt={`Ảnh bìa của ${displayName}`}
              className="h-full w-full object-cover"
            />
          </Button>
        ) : (
          <div className="relative h-28 w-full overflow-hidden bg-muted" />
        )}

        <div className="px-4">
          <div className="-mt-8 flex items-end gap-3">
            {avatarUrl ? (
              <Button
                type="button"
                variant="ghost"
                aria-label={`Xem ảnh đại diện của ${displayName}`}
                onClick={() =>
                  onOpenFullImage(fullAvatarUrl, `Ảnh đại diện - ${displayName}`, "avatar_full")
                }
                className="h-auto shrink-0 cursor-zoom-in rounded-full p-0 ring-4 ring-background hover:bg-transparent"
              >
                <UserAvatar id={userId} name={displayName} avatarUrl={avatarUrl} size={64} />
              </Button>
            ) : (
              <div className="rounded-full ring-4 ring-background">
                <UserAvatar id={userId} name={displayName} avatarUrl={avatarUrl} size={64} />
              </div>
            )}
            <div className="flex min-w-0 flex-1 items-center gap-1.5 pb-1">
              <span className="truncate text-base font-semibold text-foreground">
                {displayName}
              </span>
              {!isSelf ? (
                <Button
                  type="button"
                  variant="ghost"
                  size="icon-xs"
                  aria-label="Đặt tên gợi nhớ"
                  onClick={onOpenAlias}
                  className="shrink-0 text-muted-foreground hover:text-foreground"
                >
                  <Pencil className="h-3.5 w-3.5" aria-hidden="true" />
                </Button>
              ) : null}
            </div>
          </div>

          {currentAlias && baseName && currentAlias !== baseName ? (
            <p className="mt-1 text-xs text-muted-foreground">Tên Zalo: {baseName}</p>
          ) : null}

          {profile?.is_online || profile?.last_online_label ? (
            <div className="mt-1.5 flex items-center gap-1.5 text-xs">
              <span
                className={
                  profile.is_online
                    ? "h-2 w-2 shrink-0 rounded-full bg-online"
                    : "h-2 w-2 shrink-0 rounded-full bg-muted-foreground/50"
                }
                aria-hidden="true"
              />
              <span className={profile.is_online ? "text-online" : "text-muted-foreground"}>
                {profile.last_online_label || "Đang hoạt động"}
              </span>
            </div>
          ) : null}

          <div className="mt-4 flex items-center gap-2">
            {isSelf ? (
              <Button
                type="button"
                variant="outline"
                size="sm"
                disabled={loading || !profile}
                onClick={onStartEdit}
                className="flex-1 gap-1.5"
              >
                <Pencil className="h-4 w-4" aria-hidden="true" />
                Cập nhật
              </Button>
            ) : (
              <>
                <Button
                  type="button"
                  variant="default"
                  size="sm"
                  onClick={onMessage}
                  className="flex-1 gap-1.5"
                >
                  <MessageCircle className="h-4 w-4" aria-hidden="true" />
                  Nhắn tin
                </Button>
                {!knownFriend && !loading ? (
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    disabled={addingFriend}
                    onClick={onAddFriend}
                    className="flex-1 gap-1.5"
                  >
                    <UserPlus className="h-4 w-4" aria-hidden="true" />
                    Kết bạn
                  </Button>
                ) : null}
              </>
            )}
          </div>
        </div>

        <div className="mt-4 border-t border-border px-4 pt-3">
          <div className="mb-2 flex items-center justify-between">
            <h4 className="text-xs font-semibold text-foreground">Thông tin cá nhân</h4>
            {loading ? (
              <Loader2
                className="h-3.5 w-3.5 animate-spin text-muted-foreground"
                aria-hidden="true"
              />
            ) : null}
          </div>

          {error ? (
            <p className="text-xs text-muted-foreground">{error}</p>
          ) : (
            <div className="grid grid-cols-[100px_minmax(0,1fr)] gap-y-2 text-xs">
              {profile?.status ? (
                <>
                  <span className="text-muted-foreground">Tiểu sử</span>
                  <span className="wrap-anywhere text-foreground">{profile.status}</span>
                </>
              ) : null}

              <span className="text-muted-foreground">Giới tính</span>
              <span className="text-foreground">
                {profile ? formatGenderLabel(profile.gender) : "Đang tải…"}
              </span>

              <span className="text-muted-foreground">Ngày sinh</span>
              <span className="text-foreground tabular-nums">
                {profile?.sdob || "••/••/••••"}
              </span>

              <span className="text-muted-foreground">Điện thoại</span>
              <span className="text-foreground tabular-nums">
                {formatPhoneNumberDisplay(profile?.phone_number ?? "")}
              </span>
            </div>
          )}
        </div>

        {profile &&
        (profile.biz_pkg_id > 0 ||
          profile.biz_desc ||
          profile.biz_cate ||
          profile.biz_addr ||
          profile.biz_website ||
          profile.biz_email) ? (
          <div className="mt-4 border-t border-border px-4 pt-3">
            <div className="mb-2 flex items-center justify-between">
              <h4 className="text-xs font-semibold text-foreground">Thông tin kinh doanh</h4>
              {profile.biz_pkg_id > 0 ? (
                <span className="text-xs text-muted-foreground">Gói #{profile.biz_pkg_id}</span>
              ) : null}
            </div>
            <div className="grid grid-cols-[100px_minmax(0,1fr)] gap-y-2 text-xs">
              {profile.biz_cate ? (
                <>
                  <span className="text-muted-foreground">Danh mục</span>
                  <span className="wrap-anywhere text-foreground">{profile.biz_cate}</span>
                </>
              ) : null}
              {profile.biz_desc ? (
                <>
                  <span className="text-muted-foreground">Giới thiệu</span>
                  <span className="wrap-anywhere text-foreground">{profile.biz_desc}</span>
                </>
              ) : null}
              {profile.biz_addr ? (
                <>
                  <span className="text-muted-foreground">Địa chỉ</span>
                  <span className="wrap-anywhere text-foreground">{profile.biz_addr}</span>
                </>
              ) : null}
              {profile.biz_website ? (
                <>
                  <span className="text-muted-foreground">Website</span>
                  <span className="wrap-anywhere text-foreground">{profile.biz_website}</span>
                </>
              ) : null}
              {profile.biz_email ? (
                <>
                  <span className="text-muted-foreground">Email</span>
                  <span className="wrap-anywhere text-foreground">{profile.biz_email}</span>
                </>
              ) : null}
            </div>
          </div>
        ) : null}

        <div className="mt-4 border-t border-border px-4 pt-3">
          <h4 className="mb-2 text-xs font-semibold text-foreground">
            Hình ảnh{allFeedPhotos.length > 0 ? ` (${allFeedPhotos.length})` : ""}
          </h4>
          {feedPhotos.length === 0 ? (
            <p className="py-2 text-center text-xs text-muted-foreground">
              {loading ? "Đang tải…" : "Chưa có ảnh trên nhật ký"}
            </p>
          ) : (
            <>
              <div className="grid grid-cols-4 gap-1.5">
                {feedPhotos.map((photoUrl, idx) => {
                  const cacheKey = `feed_photo_${userId}_${idx}`;
                  return (
                    <FeedPhotoThumb
                      key={cacheKey}
                      url={photoUrl}
                      cacheKey={cacheKey}
                      senderName={displayName}
                      onOpen={onOpenViewerPhoto}
                    />
                  );
                })}
              </div>
              {allFeedPhotos.length > 4 ? (
                <Button
                  type="button"
                  variant="ghost"
                  size="xs"
                  onClick={onTogglePhotosExpanded}
                  className="mt-2 w-full text-xs text-muted-foreground hover:text-foreground"
                >
                  {photosExpanded ? "Thu gọn" : `Xem thêm (+${allFeedPhotos.length - 4})`}
                </Button>
              ) : null}
            </>
          )}
        </div>

        <div className="mt-4 border-t border-border pt-2">
          {!isSelf ? (
            <Button
              type="button"
              variant="ghost"
              disabled={mutualGroupsCount === 0}
              onClick={onOpenMutualGroups}
              className="flex h-auto w-full justify-between rounded-none px-4 py-2.5 text-left text-xs font-normal text-foreground"
            >
              <span className="flex items-center gap-2.5">
                <Users className="h-4 w-4 shrink-0 text-muted-foreground" aria-hidden="true" />
                <span>Nhóm chung ({mutualGroupsCount})</span>
              </span>
              <ChevronRight
                className="h-4 w-4 shrink-0 text-muted-foreground"
                aria-hidden="true"
              />
            </Button>
          ) : null}

          <Button
            type="button"
            variant="ghost"
            onClick={onOpenShare}
            className="flex h-auto w-full justify-start gap-2.5 rounded-none px-4 py-2.5 text-left text-xs font-normal text-foreground"
          >
            <Contact className="h-4 w-4 shrink-0 text-muted-foreground" aria-hidden="true" />
            <span>Chia sẻ danh thiếp</span>
          </Button>

          {!isSelf ? (
            <>
              <Button
                type="button"
                variant="ghost"
                disabled={busyAction !== null}
                onClick={onToggleBlock}
                className="flex h-auto w-full justify-start gap-2.5 rounded-none px-4 py-2.5 text-left text-xs font-normal text-foreground"
              >
                <Ban className="h-4 w-4 shrink-0 text-muted-foreground" aria-hidden="true" />
                <span>
                  {isBlocked ? "Bỏ chặn tin nhắn và cuộc gọi" : "Chặn tin nhắn và cuộc gọi"}
                </span>
              </Button>

              <Button
                type="button"
                variant="ghost"
                disabled={busyAction !== null}
                onClick={onOpenReport}
                className="flex h-auto w-full justify-start gap-2.5 rounded-none px-4 py-2.5 text-left text-xs font-normal text-foreground"
              >
                <AlertTriangle
                  className="h-4 w-4 shrink-0 text-muted-foreground"
                  aria-hidden="true"
                />
                <span>Báo cáo</span>
              </Button>
            </>
          ) : null}

          {!isSelf && knownFriend ? (
            <Button
              type="button"
              variant="ghost"
              disabled={busyAction !== null}
              onClick={onOpenConfirmRemove}
              className="flex h-auto w-full justify-start gap-2.5 rounded-none px-4 py-2.5 text-left text-xs font-normal text-destructive hover:bg-destructive/10 hover:text-destructive"
            >
              <Trash2 className="h-4 w-4 shrink-0" aria-hidden="true" />
              <span>Xóa kết bạn</span>
            </Button>
          ) : null}
        </div>
      </div>
    </ScrollArea>
  );
}

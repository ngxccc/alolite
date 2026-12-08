import { useEffect, useMemo, useState } from "react";
import {
  AlertTriangle,
  ArrowLeft,
  Ban,
  ChevronRight,
  Contact,
  ImageOff,
  Loader2,
  MessageCircle,
  Pencil,
  Search,
  Trash2,
  UserPlus,
  Users,
} from "lucide-react";
import {
  addFriend,
  blockUser,
  fetchMediaImage,
  fetchUserProfile,
  formatIpcError,
  removeFriend,
  reportUser,
  sendContactCard,
  setContactAlias,
  unblockUser,
  updateMyProfile,
  type UserProfileDetail,
} from "@/shared/commands";
import { jxlToJpgUrl, matchesVnQuery, normalizeAvatarUrl } from "@/shared/utils/text";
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
import { ContactAliasDialog } from "@/shared/ui/contact-alias-dialog";
import { Dialog, DialogContent, DialogHeader, DialogTitle } from "@/shared/ui/dialog";
import { Input } from "@/shared/ui/input";
import { Label } from "@/shared/ui/label";
import { RadioGroup, RadioGroupItem } from "@/shared/ui/radio-group";
import { ScrollArea } from "@/shared/ui/scroll-area";
import { Textarea } from "@/shared/ui/textarea";
import { UserAvatar } from "@/shared/ui/user-avatar";
import { useAuthStore, useChatStore, useContactsStore, useMediaUrl, useUIStore } from "@/stores";

const REPORT_REASONS = [
  { value: "1", label: "Nội dung nhạy cảm" },
  { value: "2", label: "Làm phiền / spam" },
  { value: "3", label: "Lừa đảo" },
  { value: "0", label: "Lý do khác" },
] as const;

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

function normalizePhotoThumbUrl(url: string): string {
  const trimmed = url.trim();
  if (!trimmed) return "";
  if (/^(?:data:|blob:|asset:\/\/|https?:\/\/asset\.localhost\/)/i.test(trimmed)) return trimmed;
  return jxlToJpgUrl(trimmed.replace(/^http:\/\//i, "https://"));
}

function FeedPhotoThumb({
  url,
  cacheKey,
  senderName,
  onOpen,
}: {
  url: string;
  cacheKey: string;
  senderName: string;
  onOpen: (texKey: string, fullUrl: string) => void;
}) {
  const cachedThumb = useMediaUrl(cacheKey);
  const normalizedUrl = normalizePhotoThumbUrl(url);
  const preferred = cachedThumb || normalizedUrl;
  const [src, setSrc] = useState(preferred);
  const [failed, setFailed] = useState(false);
  const [coreFetchAttempted, setCoreFetchAttempted] = useState(false);

  useEffect(() => {
    setSrc(preferred);
    setFailed(false);
  }, [preferred]);

  useEffect(() => {
    setCoreFetchAttempted(false);
  }, [cacheKey]);

  return (
    <Button
      type="button"
      variant="ghost"
      aria-label={`Xem ảnh của ${senderName}`}
      onClick={() => onOpen(cacheKey, normalizedUrl)}
      className="aspect-square h-auto w-full overflow-hidden rounded border border-border bg-muted p-0 text-muted-foreground hover:opacity-90"
    >
      {src && !failed ? (
        <img
          src={src}
          alt=""
          loading="lazy"
          decoding="async"
          referrerPolicy="no-referrer"
          onError={() => {
            if (!coreFetchAttempted && normalizedUrl) {
              setCoreFetchAttempted(true);
              void fetchMediaImage(cacheKey, normalizedUrl)
                .then((ok) => {
                  if (!ok) setFailed(true);
                })
                .catch(() => {
                  setFailed(true);
                });
              return;
            }
            setFailed(true);
          }}
          className="h-full w-full object-cover"
        />
      ) : (
        <ImageOff className="h-4 w-4 text-muted-foreground/70" aria-hidden="true" />
      )}
    </Button>
  );
}

export function UserProfileModal() {
  const target = useUIStore((s) => s.profileModalUser);
  const setProfileModalUser = useUIStore((s) => s.setProfileModalUser);
  const setActiveSection = useUIStore((s) => s.setActiveSection);
  const setInChatSearchOpen = useUIStore((s) => s.setInChatSearchOpen);
  const setImageViewerState = useUIStore((s) => s.setImageViewerState);
  const showToast = useUIStore((s) => s.showToast);

  const currentUin = useAuthStore((s) => s.uin);
  const threads = useChatStore((s) => s.threads);
  const selectThread = useChatStore((s) => s.selectThread);
  const contactAliases = useContactsStore((s) => s.contactAliases);
  const friendStatusByUid = useContactsStore((s) => s.friendStatusByUid);

  const [profile, setProfile] = useState<UserProfileDetail | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [aliasOpen, setAliasOpen] = useState(false);
  const [addingFriend, setAddingFriend] = useState(false);
  const [busyAction, setBusyAction] = useState<"block" | "remove" | "share" | "report" | null>(
    null,
  );
  const [confirmRemoveOpen, setConfirmRemoveOpen] = useState(false);
  const [shareOpen, setShareOpen] = useState(false);
  const [shareFilter, setShareFilter] = useState("");
  const [reportOpen, setReportOpen] = useState(false);
  const [reportReason, setReportReason] = useState("2");
  const [reportContent, setReportContent] = useState("");
  const [photosExpanded, setPhotosExpanded] = useState(false);
  const [viewMode, setViewMode] = useState<"profile" | "edit" | "mutual_groups">("profile");
  const [editName, setEditName] = useState("");
  const [editStatus, setEditStatus] = useState("");
  const [editGender, setEditGender] = useState("0");
  const [editDob, setEditDob] = useState("");
  const [savingProfile, setSavingProfile] = useState(false);

  const userId = target?.userId ?? "";

  useEffect(() => {
    setPhotosExpanded(false);
    setViewMode("profile");
    if (!userId) {
      setProfile(null);
      setError(null);
      setLoading(false);
      return;
    }
    let cancelled = false;
    setLoading(true);
    setError(null);
    void fetchUserProfile(userId)
      .then((res) => {
        if (!cancelled) {
          setProfile(res);
        }
      })
      .catch((err) => {
        if (!cancelled) {
          setError(formatIpcError(err));
        }
      })
      .finally(() => {
        if (!cancelled) {
          setLoading(false);
        }
      });
    return () => {
      cancelled = true;
    };
  }, [userId]);

  const dmThread = useMemo(
    () => (userId ? threads.find((t) => !t.is_group && t.id === userId) : undefined),
    [threads, userId],
  );

  const allFeedPhotos = useMemo(() => profile?.feed_photos ?? [], [profile]);
  const feedPhotos = useMemo(
    () => (photosExpanded ? allFeedPhotos : allFeedPhotos.slice(0, 4)),
    [allFeedPhotos, photosExpanded],
  );

  const mutualGroups = useMemo(() => {
    if (!userId) return [];
    return threads.filter(
      (t) => t.is_group && t.presentation.members.some((member) => member.id === userId),
    );
  }, [threads, userId]);

  const shareCandidates = useMemo(() => {
    const q = shareFilter.trim();
    return threads.filter((t) => t.id !== userId && (!q || matchesVnQuery(t.name, q)));
  }, [shareFilter, threads, userId]);

  if (!target) return null;

  const isSelf = Boolean(currentUin && userId === currentUin);
  const currentAlias = isSelf ? "" : (contactAliases[userId] ?? "");
  const baseName = profile?.display_name || profile?.zalo_name || target.name || userId;
  const displayName = currentAlias || baseName;
  const avatarUrl = normalizeAvatarUrl(profile?.avatar || target.avatar || "");
  const fullAvatarUrl = normalizeAvatarUrl(profile?.full_avatar || "") || avatarUrl;
  const coverUrl = normalizeAvatarUrl(profile?.cover || "");
  const knownFriend =
    (profile?.is_friend ?? false) || friendStatusByUid[userId] === "Friend" || Boolean(dmThread);
  const isBlocked = profile?.is_blocked ?? false;

  const openFullImage = (url: string, title: string, keyPrefix: string) => {
    if (!url) return;
    setImageViewerState({
      texKey: `${keyPrefix}_${userId}`,
      fullUrl: url,
      title,
      sender: displayName,
      time: "",
    });
  };

  const handleToggleBlock = async () => {
    setBusyAction("block");
    try {
      if (isBlocked) {
        await unblockUser(userId);
        setProfile((prev) => (prev ? { ...prev, is_blocked: false } : prev));
        showToast(`Đã bỏ chặn ${displayName}`);
      } else {
        await blockUser(userId);
        setProfile((prev) => (prev ? { ...prev, is_blocked: true } : prev));
        showToast(`Đã chặn tin nhắn và cuộc gọi từ ${displayName}`);
      }
    } catch (err) {
      showToast(formatIpcError(err), "error");
    } finally {
      setBusyAction(null);
    }
  };

  const handleConfirmRemoveFriend = async () => {
    setBusyAction("remove");
    try {
      await removeFriend(userId);
      setProfile((prev) => (prev ? { ...prev, is_friend: false } : prev));
      setConfirmRemoveOpen(false);
      showToast(`Đã xóa kết bạn với ${displayName}`);
    } catch (err) {
      showToast(formatIpcError(err), "error");
    } finally {
      setBusyAction(null);
    }
  };

  const handleShareToThread = async (
    targetThreadId: string,
    isGroup: boolean,
    targetName: string,
  ) => {
    setBusyAction("share");
    try {
      await sendContactCard(targetThreadId, isGroup, {
        user_id: userId,
        display_name: baseName,
        avatar: avatarUrl || null,
        phone: profile?.phone_number || null,
        qr_code_url: null,
        href: null,
      });
      setShareOpen(false);
      setShareFilter("");
      showToast(`Đã chia sẻ danh thiếp tới ${targetName}`);
    } catch (err) {
      showToast(formatIpcError(err), "error");
    } finally {
      setBusyAction(null);
    }
  };

  const handleSubmitReport = async () => {
    const reasonNum = Number.parseInt(reportReason, 10);
    if (reasonNum === 0 && !reportContent.trim()) {
      showToast("Vui lòng nhập nội dung báo cáo", "error");
      return;
    }
    setBusyAction("report");
    try {
      await reportUser(userId, reasonNum, reasonNum === 0 ? reportContent.trim() : undefined);
      setReportOpen(false);
      setReportContent("");
      showToast(`Đã gửi báo cáo tài khoản ${displayName}`);
    } catch (err) {
      showToast(formatIpcError(err), "error");
    } finally {
      setBusyAction(null);
    }
  };

  return (
    <>
      <Dialog open onOpenChange={(open) => !open && setProfileModalUser(null)}>
        <DialogContent className="max-w-sm overflow-hidden p-0">
          <DialogHeader className="border-b border-border px-4 py-3">
            <div className="flex items-center gap-2">
              {viewMode !== "profile" ? (
                <Button
                  type="button"
                  variant="ghost"
                  size="icon-xs"
                  aria-label="Quay lại"
                  onClick={() => setViewMode("profile")}
                  className="-ml-1 text-muted-foreground hover:text-foreground"
                >
                  <ArrowLeft className="h-4 w-4" aria-hidden="true" />
                </Button>
              ) : null}
              <DialogTitle className="text-sm font-semibold">
                {viewMode === "edit"
                  ? "Cập nhật thông tin"
                  : viewMode === "mutual_groups"
                    ? `Nhóm chung (${mutualGroups.length})`
                    : "Thông tin tài khoản"}
              </DialogTitle>
            </div>
          </DialogHeader>

          {viewMode === "mutual_groups" ? (
            <ScrollArea className="max-h-[78vh]">
              <div className="flex flex-col gap-1 p-3">
                {mutualGroups.length === 0 ? (
                  <p className="py-8 text-center text-xs text-muted-foreground">
                    Không có nhóm chung nào
                  </p>
                ) : (
                  mutualGroups.map((group) => (
                    <Button
                      key={group.id}
                      type="button"
                      variant="ghost"
                      size="sm"
                      onClick={() => {
                        setActiveSection("chat");
                        setInChatSearchOpen(false);
                        selectThread(group.id);
                        setProfileModalUser(null);
                      }}
                      className="h-auto w-full justify-start gap-2.5 px-2.5 py-2 text-left text-xs font-normal"
                    >
                      <UserAvatar
                        id={group.id}
                        name={group.name}
                        avatarUrl={group.avatar}
                        isGroup
                        size={28}
                      />
                      <span className="truncate font-medium text-foreground">{group.name}</span>
                    </Button>
                  ))
                )}
              </div>
            </ScrollArea>
          ) : viewMode === "edit" ? (
            <ScrollArea className="max-h-[78vh]">
              <div className="flex flex-col gap-3 p-4">
                <div className="flex flex-col gap-1.5">
                  <Label htmlFor="edit-profile-name" className="text-xs font-medium">
                    Tên hiển thị
                  </Label>
                  <Input
                    id="edit-profile-name"
                    value={editName}
                    onChange={(e) => setEditName(e.target.value)}
                    placeholder="Nhập tên hiển thị"
                  />
                </div>

                <div className="flex flex-col gap-1.5">
                  <Label htmlFor="edit-profile-status" className="text-xs font-medium">
                    Tiểu sử
                  </Label>
                  <Textarea
                    id="edit-profile-status"
                    value={editStatus}
                    onChange={(e) => setEditStatus(e.target.value)}
                    placeholder="Nhập tiểu sử…"
                    rows={2}
                  />
                </div>

                <div className="flex flex-col gap-1.5">
                  <span className="text-xs font-medium text-foreground">Giới tính</span>
                  <RadioGroup
                    value={editGender}
                    onValueChange={setEditGender}
                    className="flex gap-5"
                  >
                    <div className="flex items-center gap-2">
                      <RadioGroupItem value="0" id="edit-gender-male" />
                      <Label
                        htmlFor="edit-gender-male"
                        className="cursor-pointer text-sm font-normal"
                      >
                        Nam
                      </Label>
                    </div>
                    <div className="flex items-center gap-2">
                      <RadioGroupItem value="1" id="edit-gender-female" />
                      <Label
                        htmlFor="edit-gender-female"
                        className="cursor-pointer text-sm font-normal"
                      >
                        Nữ
                      </Label>
                    </div>
                  </RadioGroup>
                </div>

                <div className="flex flex-col gap-1.5">
                  <Label htmlFor="edit-profile-dob" className="text-xs font-medium">
                    Ngày sinh
                  </Label>
                  <Input
                    id="edit-profile-dob"
                    type="date"
                    value={editDob}
                    onChange={(e) => setEditDob(e.target.value)}
                  />
                </div>

                <div className="mt-2 flex justify-end gap-2">
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    onClick={() => setViewMode("profile")}
                  >
                    Hủy
                  </Button>
                  <Button
                    type="button"
                    variant="default"
                    size="sm"
                    disabled={savingProfile || !editName.trim() || !editDob}
                    onClick={() => {
                      setSavingProfile(true);
                      void updateMyProfile(
                        editName.trim(),
                        editGender === "1" ? 1 : 0,
                        editDob,
                        editStatus,
                      )
                        .then(async () => {
                          const refreshed = await fetchUserProfile(userId);
                          setProfile(refreshed);
                          useAuthStore.setState({
                            displayName: refreshed.display_name || editName.trim(),
                          });
                          setViewMode("profile");
                          showToast("Đã cập nhật thông tin tài khoản", "success");
                        })
                        .catch((err) => {
                          showToast(formatIpcError(err), "error");
                        })
                        .finally(() => setSavingProfile(false));
                    }}
                  >
                    {savingProfile ? "Đang lưu…" : "Cập nhật"}
                  </Button>
                </div>
              </div>
            </ScrollArea>
          ) : (
            <ScrollArea className="max-h-[78vh]">
              <div className="flex flex-col pb-3">
                {coverUrl ? (
                  <Button
                    type="button"
                    variant="ghost"
                    aria-label="Xem ảnh bìa"
                    onClick={() => openFullImage(coverUrl, `Ảnh bìa - ${displayName}`, "cover")}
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
                          openFullImage(
                            fullAvatarUrl,
                            `Ảnh đại diện - ${displayName}`,
                            "avatar_full",
                          )
                        }
                        className="h-auto shrink-0 cursor-zoom-in rounded-full p-0 ring-4 ring-background hover:bg-transparent"
                      >
                        <UserAvatar
                          id={userId}
                          name={displayName}
                          avatarUrl={avatarUrl}
                          size={64}
                        />
                      </Button>
                    ) : (
                      <div className="rounded-full ring-4 ring-background">
                        <UserAvatar
                          id={userId}
                          name={displayName}
                          avatarUrl={avatarUrl}
                          size={64}
                        />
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
                          onClick={() => setAliasOpen(true)}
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
                        onClick={() => {
                          setEditName(profile?.display_name || profile?.zalo_name || baseName);
                          setEditStatus(profile?.status || "");
                          setEditGender(profile?.gender === 1 ? "1" : "0");
                          const sdob = profile?.sdob ?? "";
                          const m = sdob.match(/^(\d{2})\/(\d{2})\/(\d{4})$/);
                          setEditDob(m ? `${m[3]}-${m[2]}-${m[1]}` : "1995-01-01");
                          setViewMode("edit");
                        }}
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
                          onClick={() => {
                            setActiveSection("chat");
                            setInChatSearchOpen(false);
                            selectThread(userId);
                            setProfileModalUser(null);
                          }}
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
                            onClick={() => {
                              setAddingFriend(true);
                              void addFriend(userId, displayName)
                                .then(() => {
                                  showToast(`Đã gửi lời mời kết bạn tới ${displayName}`);
                                })
                                .catch((err) => {
                                  showToast(
                                    err instanceof Error ? err.message : String(err),
                                    "error",
                                  );
                                })
                                .finally(() => setAddingFriend(false));
                            }}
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
                      <h4 className="text-xs font-semibold text-foreground">
                        Thông tin kinh doanh
                      </h4>
                      {profile.biz_pkg_id > 0 ? (
                        <span className="text-xs text-muted-foreground">
                          Gói #{profile.biz_pkg_id}
                        </span>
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
                          <span className="wrap-anywhere text-foreground">
                            {profile.biz_website}
                          </span>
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
                              onOpen={(texKey, fullUrl) =>
                                setImageViewerState({
                                  texKey,
                                  fullUrl,
                                  title: `Ảnh nhật ký - ${displayName}`,
                                  sender: displayName,
                                  time: "",
                                })
                              }
                            />
                          );
                        })}
                      </div>
                      {allFeedPhotos.length > 4 ? (
                        <Button
                          type="button"
                          variant="ghost"
                          size="xs"
                          onClick={() => setPhotosExpanded((prev) => !prev)}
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
                      disabled={mutualGroups.length === 0}
                      onClick={() => setViewMode("mutual_groups")}
                      className="flex h-auto w-full justify-between rounded-none px-4 py-2.5 text-left text-xs font-normal text-foreground"
                    >
                      <span className="flex items-center gap-2.5">
                        <Users
                          className="h-4 w-4 shrink-0 text-muted-foreground"
                          aria-hidden="true"
                        />
                        <span>Nhóm chung ({mutualGroups.length})</span>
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
                    onClick={() => setShareOpen(true)}
                    className="flex h-auto w-full justify-start gap-2.5 rounded-none px-4 py-2.5 text-left text-xs font-normal text-foreground"
                  >
                    <Contact
                      className="h-4 w-4 shrink-0 text-muted-foreground"
                      aria-hidden="true"
                    />
                    <span>Chia sẻ danh thiếp</span>
                  </Button>

                  {!isSelf ? (
                    <>
                      <Button
                        type="button"
                        variant="ghost"
                        disabled={busyAction !== null}
                        onClick={() => void handleToggleBlock()}
                        className="flex h-auto w-full justify-start gap-2.5 rounded-none px-4 py-2.5 text-left text-xs font-normal text-foreground"
                      >
                        <Ban
                          className="h-4 w-4 shrink-0 text-muted-foreground"
                          aria-hidden="true"
                        />
                        <span>
                          {isBlocked ? "Bỏ chặn tin nhắn và cuộc gọi" : "Chặn tin nhắn và cuộc gọi"}
                        </span>
                      </Button>

                      <Button
                        type="button"
                        variant="ghost"
                        disabled={busyAction !== null}
                        onClick={() => setReportOpen(true)}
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
                      onClick={() => setConfirmRemoveOpen(true)}
                      className="flex h-auto w-full justify-start gap-2.5 rounded-none px-4 py-2.5 text-left text-xs font-normal text-destructive hover:bg-destructive/10 hover:text-destructive"
                    >
                      <Trash2 className="h-4 w-4 shrink-0" aria-hidden="true" />
                      <span>Xóa kết bạn</span>
                    </Button>
                  ) : null}
                </div>
              </div>
            </ScrollArea>
          )}
        </DialogContent>
      </Dialog>

      <Dialog open={shareOpen} onOpenChange={setShareOpen}>
        <DialogContent className="max-w-sm overflow-hidden p-0">
          <DialogHeader className="border-b border-border px-4 py-3">
            <DialogTitle className="text-sm font-semibold">Chia sẻ danh thiếp</DialogTitle>
          </DialogHeader>
          <div className="flex flex-col gap-3 p-4">
            <div className="relative flex items-center">
              <Search className="pointer-events-none absolute left-3 h-4 w-4 text-muted-foreground" />
              <Input
                aria-label="Tìm hội thoại để chia sẻ danh thiếp"
                value={shareFilter}
                onChange={(e) => setShareFilter(e.target.value)}
                placeholder="Tìm hội thoại…"
                className="h-9 pl-9 text-sm"
                autoFocus
              />
            </div>
            <ScrollArea className="max-h-72 **:data-[slot=scroll-area-viewport]:max-h-72">
              <div className="flex flex-col gap-0.5">
                {shareCandidates.length === 0 ? (
                  <div className="py-6 text-center text-xs text-muted-foreground">
                    Không tìm thấy hội thoại phù hợp
                  </div>
                ) : (
                  shareCandidates.slice(0, 40).map((t) => (
                    <Button
                      key={t.id}
                      type="button"
                      variant="ghost"
                      disabled={busyAction === "share"}
                      onClick={() => void handleShareToThread(t.id, t.is_group, t.name || t.id)}
                      className="h-11 justify-start gap-2.5 px-2.5 text-left text-sm font-normal"
                    >
                      <UserAvatar
                        id={t.id}
                        name={t.name}
                        avatarUrl={t.avatar}
                        isGroup={t.is_group}
                        size={32}
                      />
                      <span className="truncate">{t.name || t.id}</span>
                    </Button>
                  ))
                )}
              </div>
            </ScrollArea>
          </div>
        </DialogContent>
      </Dialog>

      <Dialog open={reportOpen} onOpenChange={setReportOpen}>
        <DialogContent className="max-w-sm">
          <DialogHeader>
            <DialogTitle className="text-sm font-semibold">Báo cáo {displayName}</DialogTitle>
          </DialogHeader>
          <div className="flex flex-col gap-3 py-1">
            <RadioGroup value={reportReason} onValueChange={setReportReason} className="gap-2.5">
              {REPORT_REASONS.map((item) => (
                <div key={item.value} className="flex items-center gap-2">
                  <RadioGroupItem value={item.value} id={`report-reason-${item.value}`} />
                  <Label
                    htmlFor={`report-reason-${item.value}`}
                    className="cursor-pointer text-sm font-normal"
                  >
                    {item.label}
                  </Label>
                </div>
              ))}
            </RadioGroup>
            {reportReason === "0" ? (
              <Textarea
                aria-label="Nội dung báo cáo"
                value={reportContent}
                onChange={(e) => setReportContent(e.target.value)}
                placeholder="Nhập lý do báo cáo…"
                rows={3}
              />
            ) : null}
          </div>
          <div className="flex justify-end gap-2">
            <Button type="button" variant="outline" size="sm" onClick={() => setReportOpen(false)}>
              Hủy
            </Button>
            <Button
              type="button"
              variant="destructive"
              size="sm"
              disabled={busyAction === "report"}
              onClick={() => void handleSubmitReport()}
            >
              Gửi báo cáo
            </Button>
          </div>
        </DialogContent>
      </Dialog>

      <ContactAliasDialog
        open={aliasOpen}
        onOpenChange={setAliasOpen}
        friendId={userId}
        displayName={baseName}
        currentAlias={currentAlias}
        onSave={async (fid, alias) => {
          await setContactAlias(fid, alias);
          showToast(alias ? `Đã đổi tên gợi nhớ thành ${alias}` : "Đã xóa tên gợi nhớ");
        }}
      />

      <AlertDialog open={confirmRemoveOpen} onOpenChange={setConfirmRemoveOpen}>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>Xóa kết bạn</AlertDialogTitle>
            <AlertDialogDescription>
              Bạn có chắc chắn muốn xóa {displayName} khỏi danh sách bạn bè?
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>Hủy</AlertDialogCancel>
            <AlertDialogAction
              variant="destructive"
              disabled={busyAction === "remove"}
              onClick={() => void handleConfirmRemoveFriend()}
            >
              Xóa kết bạn
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </>
  );
}

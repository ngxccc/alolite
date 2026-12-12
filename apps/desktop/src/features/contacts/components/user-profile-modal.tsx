import { useEffect, useMemo, useState } from "react";
import { ArrowLeft } from "lucide-react";
import { formatIpcError, type UserProfileDetail, getIpcClient } from "@/shared/api/ipc";
import { matchesVnQuery, normalizeAvatarUrl } from "@/shared/utils/text";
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
import { useAuthStore, useChatStore, useContactsStore, useUIStore } from "@/stores";
import { ReportUserDialog, ShareContactDialog } from "./user-profile-modal/profile-action-dialogs";
import { ProfileBodyView } from "./user-profile-modal/profile-body-view";
import { ProfileEditView } from "./user-profile-modal/profile-edit-view";
import { ProfileMutualGroupsView } from "./user-profile-modal/profile-mutual-groups-view";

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
    void getIpcClient()
      .fetchUserProfile(userId)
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
      (t) =>
        !t.presentation.hidden &&
        t.is_group &&
        t.presentation.members.some((member) => member.id === userId),
    );
  }, [threads, userId]);

  const shareCandidates = useMemo(() => {
    const q = shareFilter.trim();
    return threads.filter(
      (t) => !t.presentation.hidden && t.id !== userId && (!q || matchesVnQuery(t.name, q)),
    );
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
        await getIpcClient().unblockUser(userId);
        setProfile((prev) => (prev ? { ...prev, is_blocked: false } : prev));
        showToast(`Đã bỏ chặn ${displayName}`);
      } else {
        await getIpcClient().blockUser(userId);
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
      await getIpcClient().removeFriend(userId);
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
      await getIpcClient().sendContactCard(targetThreadId, isGroup, {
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
      await getIpcClient().reportUser(
        userId,
        reasonNum,
        reasonNum === 0 ? reportContent.trim() : undefined,
      );
      setReportOpen(false);
      setReportContent("");
      showToast(`Đã gửi báo cáo tài khoản ${displayName}`);
    } catch (err) {
      showToast(formatIpcError(err), "error");
    } finally {
      setBusyAction(null);
    }
  };

  const handleSaveProfile = () => {
    setSavingProfile(true);
    void getIpcClient()
      .updateMyProfile(editName.trim(), editGender === "1" ? 1 : 0, editDob, editStatus)
      .then(async () => {
        const refreshed = await getIpcClient().fetchUserProfile(userId);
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
            <ProfileMutualGroupsView
              mutualGroups={mutualGroups}
              onSelectGroup={(groupId) => {
                setActiveSection("chat");
                setInChatSearchOpen(false);
                selectThread(groupId);
                setProfileModalUser(null);
              }}
            />
          ) : viewMode === "edit" ? (
            <ProfileEditView
              editName={editName}
              onEditNameChange={setEditName}
              editStatus={editStatus}
              onEditStatusChange={setEditStatus}
              editGender={editGender}
              onEditGenderChange={setEditGender}
              editDob={editDob}
              onEditDobChange={setEditDob}
              savingProfile={savingProfile}
              onCancel={() => setViewMode("profile")}
              onSave={handleSaveProfile}
            />
          ) : (
            <ProfileBodyView
              userId={userId}
              displayName={displayName}
              baseName={baseName}
              currentAlias={currentAlias}
              avatarUrl={avatarUrl}
              fullAvatarUrl={fullAvatarUrl}
              coverUrl={coverUrl}
              profile={profile}
              loading={loading}
              error={error}
              isSelf={isSelf}
              knownFriend={knownFriend}
              isBlocked={isBlocked}
              addingFriend={addingFriend}
              busyAction={busyAction}
              allFeedPhotos={allFeedPhotos}
              feedPhotos={feedPhotos}
              photosExpanded={photosExpanded}
              mutualGroupsCount={mutualGroups.length}
              onTogglePhotosExpanded={() => setPhotosExpanded((prev) => !prev)}
              onOpenFullImage={openFullImage}
              onOpenViewerPhoto={(texKey, fullUrl) =>
                setImageViewerState({
                  texKey,
                  fullUrl,
                  title: `Ảnh nhật ký - ${displayName}`,
                  sender: displayName,
                  time: "",
                })
              }
              onOpenAlias={() => setAliasOpen(true)}
              onStartEdit={() => {
                setEditName(profile?.display_name || profile?.zalo_name || baseName);
                setEditStatus(profile?.status || "");
                setEditGender(profile?.gender === 1 ? "1" : "0");
                const sdob = profile?.sdob ?? "";
                const m = sdob.match(/^(\d{2})\/(\d{2})\/(\d{4})$/);
                setEditDob(m ? `${m[3]}-${m[2]}-${m[1]}` : "1995-01-01");
                setViewMode("edit");
              }}
              onMessage={() => {
                setActiveSection("chat");
                setInChatSearchOpen(false);
                selectThread(userId);
                setProfileModalUser(null);
              }}
              onAddFriend={() => {
                setAddingFriend(true);
                void getIpcClient()
                  .addFriend(userId, displayName)
                  .then(() => {
                    showToast(`Đã gửi lời mời kết bạn tới ${displayName}`);
                  })
                  .catch((err) => {
                    showToast(err instanceof Error ? err.message : String(err), "error");
                  })
                  .finally(() => setAddingFriend(false));
              }}
              onOpenMutualGroups={() => setViewMode("mutual_groups")}
              onOpenShare={() => setShareOpen(true)}
              onToggleBlock={() => void handleToggleBlock()}
              onOpenReport={() => setReportOpen(true)}
              onOpenConfirmRemove={() => setConfirmRemoveOpen(true)}
            />
          )}
        </DialogContent>
      </Dialog>

      <ShareContactDialog
        open={shareOpen}
        onOpenChange={setShareOpen}
        shareFilter={shareFilter}
        onShareFilterChange={setShareFilter}
        shareCandidates={shareCandidates}
        busy={busyAction === "share"}
        onShareToThread={(tid, isGroup, name) => void handleShareToThread(tid, isGroup, name)}
      />

      <ReportUserDialog
        open={reportOpen}
        onOpenChange={setReportOpen}
        displayName={displayName}
        reportReason={reportReason}
        onReportReasonChange={setReportReason}
        reportContent={reportContent}
        onReportContentChange={setReportContent}
        busy={busyAction === "report"}
        onSubmit={() => void handleSubmitReport()}
      />

      <ContactAliasDialog
        open={aliasOpen}
        onOpenChange={setAliasOpen}
        friendId={userId}
        displayName={baseName}
        currentAlias={currentAlias}
        onSave={async (fid, alias) => {
          await getIpcClient().setContactAlias(fid, alias);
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

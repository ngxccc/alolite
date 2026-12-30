import { DirectBoardSection } from "./direct-board-section";
import { GroupBoardPanel } from "./group-board-panel";
import {
  MUTE_DURATION_PRESETS,
  computeMuteUntilSec,
  resolveMuteDurationSec,
  type MuteDurationPresetId,
} from "@/features/threads/utils/mute-presets";
import { useEffect, useState } from "react";
import {
  Bell,
  BellOff,
  ChevronDown,
  ChevronRight,
  ClipboardList,
  FileText,
  Loader2,
  Pencil,
  Pin,
  Settings,
  Trash2,
  UserCheck,
  UserPlus,
  Users,
  UserX,
  X,
} from "lucide-react";
import { formatIpcError, getIpcClient } from "@/shared/api/ipc";
import { AddGroupMembersDialog } from "./add-group-members-dialog";
import { GroupManagePanel } from "./group-manage-panel";
import { InfoDrawerMediaView, MediaThumbCell } from "./info-drawer-media-view";
import { InfoDrawerMembersView } from "./info-drawer-members-view";
import { ContactAliasDialog } from "@/shared/ui/contact-alias-dialog";
import { UserAvatar } from "@/shared/ui/user-avatar";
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
import { Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle } from "@/shared/ui/dialog";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/shared/ui/dropdown-menu";
import { Input } from "@/shared/ui/input";
import { cn } from "cn";
import {
  useAuthStore,
  useChatStore,
  useContactsStore,
  useSettingsStore,
  useUIStore,
  deleteThreadWithFeedback,
  openSafeExternalUrl,
} from "@/stores";
import { extractThreadSharedMedia } from "@/shared/domain/messages";
import {
  getGroupMemberRole,
  isCloudThread,
  isThreadMuted,
  isThreadPinned,
  threadMemberCount,
  resolveLastValidClientMessageId,
} from "@/shared/domain/threads";

function SectionHeader({
  label,
  expanded,
  onToggle,
  trailing,
}: {
  label: string;
  expanded: boolean;
  onToggle: () => void;
  trailing?: React.ReactNode;
}) {
  return (
    <Button
      type="button"
      variant="ghost"
      aria-expanded={expanded}
      onClick={onToggle}
      className="flex h-auto w-full cursor-pointer items-center justify-between rounded-none px-4 py-2.5 text-left hover:bg-accent/60"
    >
      <span className="text-xs font-semibold text-foreground">{label}</span>
      <div className="flex items-center gap-1.5 text-muted-foreground">
        {trailing}
        {expanded ? <ChevronDown className="h-4 w-4" /> : <ChevronRight className="h-4 w-4" />}
      </div>
    </Button>
  );
}

export function InfoDrawer() {
  const thread = useChatStore((s) =>
    s.selectedThreadId ? s.threadsById[s.selectedThreadId] : undefined,
  );
  const currentUin = useAuthStore((s) => s.uin);
  const infoDrawerOpen = useChatStore((s) => s.infoDrawerOpen);
  const settings = useSettingsStore((s) => s.settings);
  const togglePinThread = useSettingsStore((s) => s.togglePinThread);
  const muteThread = useSettingsStore((s) => s.muteThread);
  const toggleInfoDrawer = useChatStore((s) => s.toggleInfoDrawer);
  const friendStatusMap = useContactsStore((s) => s.friendStatusByUid);
  const userOnlineMap = useContactsStore((s) => s.userOnlineMap);
  const contactAliases = useContactsStore((s) => s.contactAliases);
  const setImageViewerState = useUIStore((s) => s.setImageViewerState);
  const infoDrawerView = useUIStore((s) => s.infoDrawerView);
  const infoDrawerMediaTab = useUIStore((s) => s.infoDrawerMediaTab);
  const setInfoDrawerView = useUIStore((s) => s.setInfoDrawerView);
  const showToast = useUIStore((s) => s.showToast);
  const scanningExternalUrl = useUIStore((s) => s.scanningExternalUrl);

  const [photosExpanded, setPhotosExpanded] = useState(true);
  const [filesExpanded, setFilesExpanded] = useState(true);
  const [linksExpanded, setLinksExpanded] = useState(true);
  const [aliasDialogOpen, setAliasDialogOpen] = useState(false);
  const [deleteConfirmOpen, setDeleteConfirmOpen] = useState(false);
  const [addMembersOpen, setAddMembersOpen] = useState(false);
  const [renameDialogOpen, setRenameDialogOpen] = useState(false);
  const [groupNameDraft, setGroupNameDraft] = useState("");
  const [renamingGroup, setRenamingGroup] = useState(false);

  const threadId = thread?.id;
  useEffect(() => {
    setAliasDialogOpen(false);
    setDeleteConfirmOpen(false);
    setAddMembersOpen(false);
    setRenameDialogOpen(false);
    setInfoDrawerView("main");
  }, [threadId, setInfoDrawerView]);

  useEffect(() => {
    if (!infoDrawerOpen) {
      setInfoDrawerView("main");
    }
  }, [infoDrawerOpen, setInfoDrawerView]);

  if (!infoDrawerOpen || !thread) return null;

  const isCloud = isCloudThread(thread);
  const friendStatus = friendStatusMap[thread.id] ?? "Unknown";
  const myRole = thread.is_group ? getGroupMemberRole(thread, currentUin) : "member";
  const isLeader = myRole === "owner" || myRole === "admin";
  const canEditAlias = !thread.is_group && !isCloud && friendStatus !== "Stranger";
  const canEditGroupName =
    thread.is_group && (isLeader || !thread.presentation.group_settings?.block_name);
  const online = userOnlineMap[thread.id];
  const showOnlineStatus = settings?.show_online_status ?? true;
  const onlineLabel = showOnlineStatus && online?.[1]?.trim() ? online[1].trim() : "";
  const muted = settings ? isThreadMuted(thread, settings) : false;
  const pinned = isThreadPinned(thread, settings);
  const memberCount = threadMemberCount(thread);

  const {
    photos: sharedPhotos,
    files: sharedFiles,
    links: sharedLinks,
  } = extractThreadSharedMedia(thread.messages);

  const handleTogglePin = () => {
    void togglePinThread(thread.id, thread.is_group);
  };

  const handleUnmute = () => {
    void muteThread(thread.id, thread.is_group, -1, false, null);
  };

  const handleMuteForPreset = (presetId: MuteDurationPresetId) => {
    const durationSec = resolveMuteDurationSec(presetId);
    void muteThread(
      thread.id,
      thread.is_group,
      durationSec,
      true,
      computeMuteUntilSec(durationSec),
    );
  };

  const ActionBtn = ({
    icon,
    label,
    onClick,
    active = false,
    ...rest
  }: {
    icon: React.ReactNode;
    label: string;
    onClick?: () => void;
    active?: boolean;
  } & Omit<React.ComponentProps<typeof Button>, "children" | "onClick" | "variant" | "type">) => (
    <Button
      type="button"
      variant="ghost"
      onClick={onClick}
      className="group flex h-auto w-full min-w-0 cursor-pointer flex-col items-center gap-1.5 px-1 py-0 whitespace-normal hover:bg-transparent"
      {...rest}
    >
      <div
        className={cn(
          "flex h-10 w-10 shrink-0 items-center justify-center rounded-full transition-colors",
          active
            ? "bg-primary/20 text-primary"
            : "bg-secondary text-foreground/80 group-hover:bg-secondary/70",
        )}
      >
        {icon}
      </div>
      <span className="text-center text-[11px] leading-tight text-muted-foreground group-hover:text-foreground">
        {label}
      </span>
    </Button>
  );

  const actionButtons = (
    <div
      className={cn(
        "grid items-start gap-1 px-2 py-4",
        thread.is_group ? "grid-cols-4" : "grid-cols-2",
      )}
    >
      {muted ? (
        <ActionBtn
          icon={<BellOff className="h-5 w-5" aria-hidden="true" />}
          label="Bật TB"
          onClick={handleUnmute}
          active
        />
      ) : (
        <DropdownMenu>
          <DropdownMenuTrigger
            render={
              <ActionBtn
                icon={<Bell className="h-5 w-5" aria-hidden="true" />}
                label="Tắt thông báo"
              />
            }
          />
          <DropdownMenuContent align="center">
            {MUTE_DURATION_PRESETS.map((opt) => (
              <DropdownMenuItem key={opt.id} onClick={() => handleMuteForPreset(opt.id)}>
                {opt.label}
              </DropdownMenuItem>
            ))}
          </DropdownMenuContent>
        </DropdownMenu>
      )}
      <ActionBtn
        icon={<Pin className="h-5 w-5" aria-hidden="true" />}
        label={pinned ? "Bỏ ghim" : "Ghim"}
        onClick={handleTogglePin}
        active={pinned}
      />
      {thread.is_group ? (
        <>
          <ActionBtn
            icon={<UserPlus className="h-5 w-5" aria-hidden="true" />}
            label="Thêm thành viên"
            onClick={() => setAddMembersOpen(true)}
          />
          <ActionBtn
            icon={<Settings className="h-5 w-5" aria-hidden="true" />}
            label="Quản lý nhóm"
            onClick={() => setInfoDrawerView("manage")}
          />
        </>
      ) : null}
    </div>
  );

  if (infoDrawerView === "board") {
    if (thread.is_group) {
      return <GroupBoardPanel thread={thread} onBack={() => setInfoDrawerView("main")} />;
    }
    if (!isCloud) {
      return <DirectBoardSection thread={thread} onBack={() => setInfoDrawerView("main")} />;
    }
  }

  if (infoDrawerView === "manage" && thread.is_group) {
    return (
      <>
        <GroupManagePanel
          thread={thread}
          myRole={myRole}
          onBack={() => setInfoDrawerView("main")}
        />
        <AddGroupMembersDialog
          open={addMembersOpen}
          onOpenChange={setAddMembersOpen}
          thread={thread}
        />
      </>
    );
  }

  if (infoDrawerView === "members" && thread.is_group) {
    return (
      <InfoDrawerMembersView
        thread={thread}
        currentUin={currentUin}
        myRole={myRole}
        addMembersOpen={addMembersOpen}
        onAddMembersOpenChange={setAddMembersOpen}
        onBack={() => setInfoDrawerView("main")}
      />
    );
  }

  if (infoDrawerView === "media") {
    return (
      <InfoDrawerMediaView
        activeTab={infoDrawerMediaTab}
        sharedPhotos={sharedPhotos}
        sharedFiles={sharedFiles}
        sharedLinks={sharedLinks}
        scanningExternalUrl={scanningExternalUrl}
        onTabChange={(tab) => setInfoDrawerView("media", tab)}
        onOpenImage={setImageViewerState}
        onBack={() => setInfoDrawerView("main")}
      />
    );
  }

  return (
    <aside
      aria-label="Thông tin hội thoại"
      className="fixed inset-y-0 right-0 z-40 flex h-full w-75 shrink-0 flex-col overflow-y-auto border-l border-border bg-background/95 text-foreground shadow-xl backdrop-blur-xs lg:static lg:bg-muted/20 lg:shadow-none"
    >
      <div className="relative flex h-16 shrink-0 items-center justify-center border-b border-border px-4">
        <span className="text-sm font-semibold text-foreground">
          {thread.is_group ? "Thông tin nhóm" : "Thông tin hội thoại"}
        </span>
        <Button
          type="button"
          variant="ghost"
          size="icon-sm"
          aria-label="Đóng thông tin"
          onClick={toggleInfoDrawer}
          className="absolute right-3 inline-flex h-7 w-7 cursor-pointer items-center justify-center rounded-md text-muted-foreground hover:bg-accent hover:text-foreground"
        >
          <X className="h-4 w-4" />
        </Button>
      </div>

      <div className="flex flex-col items-center gap-1.5 border-b border-border px-4 py-4 text-center">
        <UserAvatar
          id={thread.id}
          name={thread.name}
          avatarUrl={thread.avatar}
          isGroup={thread.is_group}
          size={56}
        />
        <div
          className={`relative mt-1 inline-flex max-w-full items-center justify-center${
            canEditAlias || canEditGroupName ? " px-7" : ""
          }`}
        >
          <span className="max-w-48 truncate text-sm font-semibold text-foreground">
            {thread.name || thread.id}
          </span>
          {canEditAlias ? (
            <Button
              type="button"
              variant="ghost"
              size="icon-sm"
              aria-label="Đặt biệt danh"
              onClick={() => setAliasDialogOpen(true)}
              className="absolute right-0 h-6 w-6 shrink-0 text-muted-foreground hover:text-foreground"
            >
              <Pencil className="h-3.5 w-3.5" aria-hidden="true" />
            </Button>
          ) : canEditGroupName ? (
            <Button
              type="button"
              variant="ghost"
              size="icon-sm"
              aria-label="Đổi tên nhóm"
              onClick={() => {
                setGroupNameDraft(thread.name || "");
                setRenameDialogOpen(true);
              }}
              className="absolute right-0 h-6 w-6 shrink-0 text-muted-foreground hover:text-foreground"
            >
              <Pencil className="h-3.5 w-3.5" aria-hidden="true" />
            </Button>
          ) : null}
        </div>

        <div className="text-xs text-muted-foreground tabular-nums">
          {thread.is_group
            ? `${memberCount} thành viên`
            : isCloud
              ? "Lưu trữ đám mây cá nhân"
              : friendStatus === "Friend"
                ? `Đã kết bạn${onlineLabel ? ` · ${onlineLabel}` : ""}`
                : friendStatus === "Stranger"
                  ? "Người lạ · Chưa kết bạn"
                  : "Đang kiểm tra…"}
        </div>

        {!thread.is_group && !isCloud && friendStatus !== "Friend" ? (
          <div className="mt-2 flex flex-wrap justify-center gap-1.5">
            {friendStatus === "Stranger" ? (
              <Button
                variant="default"
                size="sm"
                onClick={() => void getIpcClient().addFriend(thread.id, thread.name)}
              >
                <UserPlus className="h-3.5 w-3.5" /> Kết bạn
              </Button>
            ) : null}
            {friendStatus === "IncomingPending" ? (
              <>
                <Button
                  variant="default"
                  size="sm"
                  onClick={() => void getIpcClient().acceptFriend(thread.id, thread.name)}
                >
                  <UserCheck className="h-3.5 w-3.5" /> Đồng ý
                </Button>
                <Button
                  variant="outline"
                  size="sm"
                  onClick={() => void getIpcClient().rejectFriend(thread.id, thread.name)}
                >
                  <UserX className="h-3.5 w-3.5" /> Từ chối
                </Button>
              </>
            ) : null}
            {friendStatus === "OutgoingPending" ? (
              <Button
                variant="outline"
                size="sm"
                onClick={() => void getIpcClient().undoFriend(thread.id, thread.name)}
              >
                Thu hồi lời mời
              </Button>
            ) : null}
          </div>
        ) : null}
      </div>

      <div className="border-b border-border">{actionButtons}</div>

      {thread.is_group ? (
        <div className="border-b border-border">
          <Button
            type="button"
            variant="ghost"
            onClick={() => setInfoDrawerView("members")}
            className="flex h-auto w-full cursor-pointer items-center justify-between rounded-none px-4 py-3 text-left hover:bg-accent/60"
          >
            <span className="flex items-center gap-2.5">
              <Users className="h-4 w-4 shrink-0 text-muted-foreground" aria-hidden="true" />
              <span className="text-xs font-semibold text-foreground">Thành viên nhóm</span>
            </span>
            <span className="flex items-center gap-1.5 text-xs text-muted-foreground tabular-nums">
              <span>{memberCount}</span>
              <ChevronRight className="h-4 w-4" aria-hidden="true" />
            </span>
          </Button>
        </div>
      ) : null}

      {thread.is_group ? (
        <div className="border-b border-border">
          <Button
            type="button"
            variant="ghost"
            onClick={() => setInfoDrawerView("board")}
            className="flex h-auto w-full cursor-pointer items-center justify-between rounded-none px-4 py-3 text-left hover:bg-accent/60"
          >
            <span className="flex items-center gap-2.5">
              <ClipboardList
                className="h-4 w-4 shrink-0 text-muted-foreground"
                aria-hidden="true"
              />
              <span className="text-xs font-semibold text-foreground">Bảng tin nhóm</span>
            </span>
            <ChevronRight className="h-4 w-4 text-muted-foreground" aria-hidden="true" />
          </Button>
        </div>
      ) : !isCloud ? (
        <div className="border-b border-border">
          <Button
            type="button"
            variant="ghost"
            onClick={() => setInfoDrawerView("board")}
            className="flex h-auto w-full cursor-pointer items-center justify-between rounded-none px-4 py-3 text-left hover:bg-accent/60"
          >
            <span className="flex items-center gap-2.5">
              <Bell className="h-4 w-4 shrink-0 text-muted-foreground" aria-hidden="true" />
              <span className="text-xs font-semibold text-foreground">
                Nhắc hẹn &amp; Việc cần làm
              </span>
            </span>
            <ChevronRight className="h-4 w-4 text-muted-foreground" aria-hidden="true" />
          </Button>
        </div>
      ) : null}

      <div className="border-b border-border">
        <SectionHeader
          label="Ảnh/Video"
          expanded={photosExpanded}
          onToggle={() => setPhotosExpanded((p) => !p)}
        />
        {photosExpanded ? (
          <div className="flex flex-col gap-2.5 px-4 pb-3">
            {sharedPhotos.length === 0 ? (
              <p className="py-2 text-center text-xs text-muted-foreground">Chưa có hình ảnh nào</p>
            ) : (
              <>
                <div className="grid grid-cols-4 gap-1.5">
                  {sharedPhotos.slice(0, 8).map((m) => (
                    <MediaThumbCell
                      key={`img_${m.id || m.ts}`}
                      msg={m}
                      onOpen={setImageViewerState}
                    />
                  ))}
                </div>
                <Button
                  type="button"
                  variant="secondary"
                  size="sm"
                  onClick={() => setInfoDrawerView("media", "photos")}
                  className="h-8 w-full text-xs font-medium"
                >
                  Xem tất cả
                </Button>
              </>
            )}
          </div>
        ) : null}
      </div>

      <div className="border-b border-border">
        <SectionHeader
          label="File"
          expanded={filesExpanded}
          onToggle={() => setFilesExpanded((p) => !p)}
        />
        {filesExpanded ? (
          <div className="flex flex-col gap-2 px-4 pb-3">
            {sharedFiles.length === 0 ? (
              <p className="py-2 text-center text-xs text-muted-foreground">
                Chưa có file nào được chia sẻ
              </p>
            ) : (
              <>
                {sharedFiles.slice(0, 3).map((m) => (
                  <div
                    key={m.id || m.ts}
                    className="flex items-center justify-between gap-2 rounded-md border border-border bg-background p-2"
                  >
                    <div className="flex min-w-0 items-center gap-2">
                      <FileText className="h-4 w-4 shrink-0 text-muted-foreground" />
                      <span className="truncate text-xs font-medium text-foreground">
                        {m.link_title || m.text || "Tập tin"}
                      </span>
                    </div>
                    <span className="shrink-0 text-[11px] text-muted-foreground tabular-nums">
                      {m.time}
                    </span>
                  </div>
                ))}
                {sharedFiles.length > 3 ? (
                  <Button
                    type="button"
                    variant="secondary"
                    size="sm"
                    onClick={() => setInfoDrawerView("media", "files")}
                    className="h-8 w-full text-xs font-medium"
                  >
                    Xem tất cả
                  </Button>
                ) : null}
              </>
            )}
          </div>
        ) : null}
      </div>

      <div className="border-b border-border">
        <SectionHeader
          label="Link"
          expanded={linksExpanded}
          onToggle={() => setLinksExpanded((p) => !p)}
        />
        {linksExpanded ? (
          <div className="flex flex-col gap-2 px-4 pb-3">
            {sharedLinks.length === 0 ? (
              <p className="py-2 text-center text-xs text-muted-foreground">
                Chưa có liên kết nào được chia sẻ
              </p>
            ) : (
              <>
                {sharedLinks.slice(0, 3).map((m) => {
                  const linkUrl = m.link_url?.trim() ?? "";
                  const sourceKey = `drawer:${m.id || m.ts}`;
                  const isScanning = Boolean(linkUrl && scanningExternalUrl === sourceKey);
                  return (
                    <Button
                      key={m.id || m.ts}
                      type="button"
                      variant="ghost"
                      disabled={!linkUrl || isScanning}
                      aria-busy={isScanning}
                      onClick={() => linkUrl && void openSafeExternalUrl(linkUrl, sourceKey)}
                      className="flex h-auto w-full flex-col items-start gap-0.5 rounded-md border border-border bg-background p-2 text-left font-normal transition-colors hover:bg-accent"
                    >
                      <span className="w-full truncate text-xs font-medium text-foreground">
                        {m.link_title || linkUrl}
                      </span>
                      <span className="flex w-full items-center gap-1 truncate text-[11px] text-muted-foreground">
                        {isScanning ? (
                          <>
                            <Loader2 className="h-3 w-3 shrink-0 animate-spin" aria-hidden="true" />
                            <span>Đang kiểm tra an toàn liên kết…</span>
                          </>
                        ) : (
                          linkUrl
                        )}
                      </span>
                    </Button>
                  );
                })}
                {sharedLinks.length > 3 ? (
                  <Button
                    type="button"
                    variant="secondary"
                    size="sm"
                    onClick={() => setInfoDrawerView("media", "links")}
                    className="h-8 w-full text-xs font-medium"
                  >
                    Xem tất cả
                  </Button>
                ) : null}
              </>
            )}
          </div>
        ) : null}
      </div>

      <div className="border-t border-border">
        <Button
          type="button"
          variant="ghost"
          className="flex h-auto w-full cursor-pointer items-center justify-center gap-2 rounded-none py-3 text-xs font-medium text-destructive hover:bg-destructive/5 hover:text-destructive"
          onClick={() => setDeleteConfirmOpen(true)}
        >
          <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
          Xóa cuộc trò chuyện
        </Button>
      </div>
      <AlertDialog open={deleteConfirmOpen} onOpenChange={setDeleteConfirmOpen}>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>Xóa cuộc trò chuyện?</AlertDialogTitle>
            <AlertDialogDescription>
              Bạn có chắc muốn xóa cuộc trò chuyện với{" "}
              <span className="font-medium text-foreground">{thread.name || thread.id}</span>? Hành
              động này không thể hoàn tác.
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>Hủy</AlertDialogCancel>
            <AlertDialogAction
              variant="destructive"
              onClick={() => {
                setDeleteConfirmOpen(false);
                void deleteThreadWithFeedback(
                  thread.id,
                  thread.is_group,
                  resolveLastValidClientMessageId(thread),
                );
              }}
            >
              Xóa cuộc trò chuyện
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
      {thread.is_group ? (
        <>
          <AddGroupMembersDialog
            open={addMembersOpen}
            onOpenChange={setAddMembersOpen}
            thread={thread}
          />
          <Dialog open={renameDialogOpen} onOpenChange={setRenameDialogOpen}>
            <DialogContent className="sm:max-w-sm">
              <DialogHeader>
                <DialogTitle>Đổi tên nhóm</DialogTitle>
              </DialogHeader>
              <form
                onSubmit={(e) => {
                  e.preventDefault();
                  const next = groupNameDraft.trim();
                  if (!next || renamingGroup) return;
                  setRenamingGroup(true);
                  void getIpcClient()
                    .updateGroupName(thread.id, next)
                    .then(() => {
                      setRenameDialogOpen(false);
                      showToast("Đã cập nhật tên nhóm", "success");
                    })
                    .catch((err) => showToast(formatIpcError(err), "error"))
                    .finally(() => setRenamingGroup(false));
                }}
                className="flex flex-col gap-3"
              >
                <Input
                  value={groupNameDraft}
                  onChange={(e) => setGroupNameDraft(e.target.value)}
                  placeholder="Nhập tên nhóm mới..."
                  autoFocus
                />
                <DialogFooter>
                  <Button
                    type="button"
                    variant="outline"
                    onClick={() => setRenameDialogOpen(false)}
                    disabled={renamingGroup}
                  >
                    Huỷ
                  </Button>
                  <Button type="submit" disabled={!groupNameDraft.trim() || renamingGroup}>
                    {renamingGroup ? "Đang lưu..." : "Lưu"}
                  </Button>
                </DialogFooter>
              </form>
            </DialogContent>
          </Dialog>
        </>
      ) : null}
      {!thread.is_group && !isCloud && friendStatus !== "Stranger" && (
        <ContactAliasDialog
          key={thread.id}
          open={aliasDialogOpen}
          onOpenChange={setAliasDialogOpen}
          friendId={thread.id}
          displayName={thread.name || thread.id}
          currentAlias={contactAliases[thread.id] ?? ""}
          onSave={(friendId, alias) => getIpcClient().setContactAlias(friendId, alias)}
        />
      )}
    </aside>
  );
}

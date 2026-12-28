import { DirectBoardSection } from "./direct-board-section";
import { GroupBoardPanel } from "./group-board-panel";
import { InfoDrawerActionButtons } from "./info-drawer/info-drawer-actions";
import { DeleteThreadDialog, RenameGroupDialog } from "./info-drawer/info-drawer-dialogs";
import { InfoDrawerMediaView } from "./info-drawer/info-drawer-media-view";
import { InfoDrawerProfileHeader } from "./info-drawer/info-drawer-profile-header";
import {
  InfoDrawerMembersView,
  type MemberActionConfirmState,
} from "./info-drawer/info-drawer-members-view";
import {
  MediaThumbCell,
  SectionHeader,
  SharedFileRow,
  SharedLinkButton,
} from "./info-drawer/info-drawer-shared-media";
import {
  computeMuteUntilSec,
  resolveMuteDurationSec,
  type MuteDurationPresetId,
} from "@/features/threads/utils/mute-presets";
import { useEffect, useState } from "react";
import { Bell, ChevronRight, ClipboardList, Trash2, Users, X } from "lucide-react";
import { formatIpcError, getIpcClient } from "@/shared/api/ipc";
import { AddGroupMembersDialog } from "./add-group-members-dialog";
import { GroupManagePanel } from "./group-manage-panel";
import { ContactAliasDialog } from "@/shared/ui/contact-alias-dialog";
import { Button } from "@/shared/ui/button";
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
  const [memberQuery, setMemberQuery] = useState("");
  const [aliasDialogOpen, setAliasDialogOpen] = useState(false);
  const [deleteConfirmOpen, setDeleteConfirmOpen] = useState(false);
  const [addMembersOpen, setAddMembersOpen] = useState(false);
  const [renameDialogOpen, setRenameDialogOpen] = useState(false);
  const [groupNameDraft, setGroupNameDraft] = useState("");
  const [renamingGroup, setRenamingGroup] = useState(false);
  const [memberActionConfirm, setMemberActionConfirm] = useState<MemberActionConfirmState | null>(
    null,
  );

  const threadId = thread?.id;
  useEffect(() => {
    setAliasDialogOpen(false);
    setDeleteConfirmOpen(false);
    setAddMembersOpen(false);
    setRenameDialogOpen(false);
    setMemberActionConfirm(null);
    setMemberQuery("");
    setInfoDrawerView("main");
  }, [threadId, setInfoDrawerView]);

  useEffect(() => {
    if (!infoDrawerOpen) {
      setMemberQuery("");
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

  const handleOpenExternalUrl = (url: string, sourceKey: string) => {
    void openSafeExternalUrl(url, sourceKey);
  };

  const handleSubmitRenameGroup = () => {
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
  };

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
        memberCount={memberCount}
        memberQuery={memberQuery}
        onMemberQueryChange={setMemberQuery}
        addMembersOpen={addMembersOpen}
        onAddMembersOpenChange={setAddMembersOpen}
        memberActionConfirm={memberActionConfirm}
        onMemberActionConfirmChange={setMemberActionConfirm}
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
        onBack={() => setInfoDrawerView("main")}
        onTabChange={(tab) => setInfoDrawerView("media", tab)}
        onOpenImage={setImageViewerState}
        onOpenExternalUrl={handleOpenExternalUrl}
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

      <InfoDrawerProfileHeader
        thread={thread}
        isCloud={isCloud}
        friendStatus={friendStatus}
        memberCount={memberCount}
        onlineLabel={onlineLabel}
        canEditAlias={canEditAlias}
        canEditGroupName={canEditGroupName}
        onEditAlias={() => setAliasDialogOpen(true)}
        onEditGroupName={() => {
          setGroupNameDraft(thread.name || "");
          setRenameDialogOpen(true);
        }}
      />

      <div className="border-b border-border">
        <InfoDrawerActionButtons
          isGroup={thread.is_group}
          muted={muted}
          pinned={pinned}
          onUnmute={handleUnmute}
          onMuteForPreset={handleMuteForPreset}
          onTogglePin={handleTogglePin}
          onAddMembers={() => setAddMembersOpen(true)}
          onOpenManage={() => setInfoDrawerView("manage")}
        />
      </div>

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
                  <SharedFileRow key={m.id || m.ts} msg={m} />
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
                {sharedLinks.slice(0, 3).map((m) => (
                  <SharedLinkButton
                    key={m.id || m.ts}
                    msg={m}
                    scanningExternalUrl={scanningExternalUrl}
                    onOpenExternalUrl={handleOpenExternalUrl}
                  />
                ))}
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

      <DeleteThreadDialog
        open={deleteConfirmOpen}
        onOpenChange={setDeleteConfirmOpen}
        threadName={thread.name || thread.id}
        onConfirm={() => {
          setDeleteConfirmOpen(false);
          void deleteThreadWithFeedback(
            thread.id,
            thread.is_group,
            resolveLastValidClientMessageId(thread),
          );
        }}
      />

      {thread.is_group ? (
        <>
          <AddGroupMembersDialog
            open={addMembersOpen}
            onOpenChange={setAddMembersOpen}
            thread={thread}
          />
          <RenameGroupDialog
            open={renameDialogOpen}
            onOpenChange={setRenameDialogOpen}
            groupNameDraft={groupNameDraft}
            onGroupNameDraftChange={setGroupNameDraft}
            renaming={renamingGroup}
            onSubmit={handleSubmitRenameGroup}
          />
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

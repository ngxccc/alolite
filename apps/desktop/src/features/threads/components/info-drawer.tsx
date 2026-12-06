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
  FileText,
  Loader2,
  Pencil,
  Pin,
  Trash2,
  UserCheck,
  UserPlus,
  Users,
  UserX,
  X,
} from "lucide-react";
import {
  acceptFriend,
  addFriend,
  deleteThreadWithFeedback,
  openSafeExternalUrl,
  rejectFriend,
  setContactAlias,
  undoFriend,
} from "@/shared/commands";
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
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/shared/ui/dropdown-menu";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/shared/ui/tabs";
import { cn } from "cn";
import { jxlToJpgUrl } from "@/shared/utils/text";
import type { ChatMessage } from "@/shared/types/ipc.generated";
import {
  useChatStore,
  useContactsStore,
  useMediaUrl,
  useSettingsStore,
  useUIStore,
  type ImageViewerState,
} from "@/stores";
import { extractThreadSharedMedia } from "@/shared/domain/messages";
import {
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
      className="flex h-auto w-full cursor-pointer items-center justify-between rounded-none px-4 py-2.5 text-left hover:bg-accent/50"
    >
      <span className="text-xs font-semibold text-foreground">{label}</span>
      <div className="flex items-center gap-1.5 text-muted-foreground">
        {trailing}
        {expanded ? <ChevronDown className="h-4 w-4" /> : <ChevronRight className="h-4 w-4" />}
      </div>
    </Button>
  );
}

function MediaThumbCell({
  msg,
  onOpen,
}: {
  msg: ChatMessage;
  onOpen: (viewer: ImageViewerState) => void;
}) {
  const key = `img_${msg.id || msg.ts}`;
  const cachedThumb = useMediaUrl(key);
  const fullUrl = msg.link_url ?? msg.link_thumb ?? "";
  const thumbSrc = cachedThumb || jxlToJpgUrl(msg.link_thumb ?? msg.link_url ?? "");

  return (
    <Button
      type="button"
      variant="ghost"
      onClick={() =>
        onOpen({
          texKey: key,
          fullUrl,
          title: msg.link_title || "Hình ảnh",
          sender: msg.sender,
          time: msg.time,
        })
      }
      className="aspect-square h-auto w-full overflow-hidden rounded border border-border bg-muted p-0 text-xs text-muted-foreground hover:opacity-90"
    >
      {thumbSrc ? (
        <img
          src={thumbSrc}
          alt="Ảnh"
          loading="lazy"
          decoding="async"
          className="h-full w-full object-cover"
        />
      ) : (
        <div className="flex h-full items-center justify-center">Ảnh</div>
      )}
    </Button>
  );
}

export function InfoDrawer() {
  const thread = useChatStore((s) =>
    s.selectedThreadId ? s.threadsById[s.selectedThreadId] : undefined,
  );
  const infoDrawerOpen = useChatStore((s) => s.infoDrawerOpen);
  const settings = useSettingsStore((s) => s.settings);
  const togglePinThread = useSettingsStore((s) => s.togglePinThread);
  const muteThread = useSettingsStore((s) => s.muteThread);
  const toggleInfoDrawer = useChatStore((s) => s.toggleInfoDrawer);
  const friendStatusMap = useContactsStore((s) => s.friendStatusByUid);
  const userOnlineMap = useContactsStore((s) => s.userOnlineMap);
  const contactAliases = useContactsStore((s) => s.contactAliases);
  const setImageViewerState = useUIStore((s) => s.setImageViewerState);
  const scanningExternalUrl = useUIStore((s) => s.scanningExternalUrl);

  const [membersExpanded, setMembersExpanded] = useState(true);
  const [aliasDialogOpen, setAliasDialogOpen] = useState(false);
  const [deleteConfirmOpen, setDeleteConfirmOpen] = useState(false);

  const threadId = thread?.id;
  useEffect(() => {
    setAliasDialogOpen(false);
    setDeleteConfirmOpen(false);
  }, [threadId, infoDrawerOpen]);

  if (!infoDrawerOpen || !thread) return null;

  const isCloud = isCloudThread(thread);
  const friendStatus = friendStatusMap[thread.id] ?? "Unknown";
  const canEditAlias = !thread.is_group && !isCloud && friendStatus !== "Stranger";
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
      className="group flex h-auto cursor-pointer flex-col items-center gap-1.5 p-0 hover:bg-transparent"
      {...rest}
    >
      <div
        className={cn(
          "flex h-10 w-10 items-center justify-center rounded-full transition-colors",
          active
            ? "bg-primary/20 text-primary"
            : "bg-secondary text-foreground/80 group-hover:bg-secondary/70",
        )}
      >
        {icon}
      </div>
      <span className="text-xs leading-tight text-muted-foreground group-hover:text-foreground">
        {label}
      </span>
    </Button>
  );

  const actionButtons = (
    <div className="grid grid-cols-2 gap-1 px-3 py-4">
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
    </div>
  );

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
            canEditAlias ? " px-7" : ""
          }`}
        >
          <span className="max-w-48 truncate text-sm font-semibold text-foreground">
            {thread.name || thread.id}
          </span>
          {canEditAlias && (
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
          )}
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
                onClick={() => void addFriend(thread.id, thread.name)}
              >
                <UserPlus className="h-3.5 w-3.5" /> Kết bạn
              </Button>
            ) : null}
            {friendStatus === "IncomingPending" ? (
              <>
                <Button
                  variant="default"
                  size="sm"
                  onClick={() => void acceptFriend(thread.id, thread.name)}
                >
                  <UserCheck className="h-3.5 w-3.5" /> Đồng ý
                </Button>
                <Button
                  variant="outline"
                  size="sm"
                  onClick={() => void rejectFriend(thread.id, thread.name)}
                >
                  <UserX className="h-3.5 w-3.5" /> Từ chối
                </Button>
              </>
            ) : null}
            {friendStatus === "OutgoingPending" ? (
              <Button
                variant="outline"
                size="sm"
                onClick={() => void undoFriend(thread.id, thread.name)}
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
          <SectionHeader
            label="Thành viên nhóm"
            expanded={membersExpanded}
            onToggle={() => setMembersExpanded((p) => !p)}
          />
          {membersExpanded ? (
            <div className="flex flex-col px-4 pb-2">
              <div className="flex items-center gap-3 py-2 text-foreground">
                <Users className="h-4 w-4 shrink-0 text-muted-foreground" />
                <span className="text-xs tabular-nums">{memberCount} thành viên</span>
              </div>
              {thread.presentation.members.length > 0 ? (
                <div className="flex max-h-44 flex-col gap-0.5 overflow-y-auto pt-1 pb-1">
                  {thread.presentation.members.map((m) => (
                    <div key={m.id} className="flex items-center gap-2.5 py-1">
                      <UserAvatar id={m.id} name={m.name} avatarUrl={m.avatar} size={28} />
                      <span className="truncate text-xs text-foreground">{m.name || m.id}</span>
                    </div>
                  ))}
                </div>
              ) : null}
            </div>
          ) : null}
        </div>
      ) : null}

      <Tabs defaultValue="photos" className="flex flex-1 flex-col">
        <div className="border-b border-border p-3">
          <TabsList className="grid w-full grid-cols-3 rounded-md bg-muted p-1">
            <TabsTrigger value="photos" className="py-1 text-xs font-medium">
              Ảnh
            </TabsTrigger>
            <TabsTrigger value="files" className="py-1 text-xs font-medium">
              File
            </TabsTrigger>
            <TabsTrigger value="links" className="py-1 text-xs font-medium">
              Link
            </TabsTrigger>
          </TabsList>
        </div>

        <TabsContent value="photos" className="mt-0 flex-1 p-3">
          {sharedPhotos.length === 0 ? (
            <p className="py-6 text-center text-xs text-muted-foreground">Chưa có hình ảnh nào</p>
          ) : (
            <div className="flex flex-col gap-2">
              <div className="flex items-center justify-between">
                <span className="text-xs font-medium text-muted-foreground">Ảnh gần đây</span>
                <span className="text-xs text-muted-foreground tabular-nums">
                  {sharedPhotos.length} ảnh
                </span>
              </div>
              <div className="grid grid-cols-3 gap-1.5">
                {sharedPhotos.map((m) => (
                  <MediaThumbCell
                    key={`img_${m.id || m.ts}`}
                    msg={m}
                    onOpen={setImageViewerState}
                  />
                ))}
              </div>
            </div>
          )}
        </TabsContent>

        <TabsContent value="files" className="mt-0 flex-1 p-3">
          {sharedFiles.length === 0 ? (
            <p className="py-6 text-center text-xs text-muted-foreground">
              Chưa có file nào được chia sẻ
            </p>
          ) : (
            <div className="flex flex-col gap-2">
              <span className="text-xs font-medium text-muted-foreground">Tệp gần đây</span>
              {sharedFiles.map((m) => (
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
            </div>
          )}
        </TabsContent>

        <TabsContent value="links" className="mt-0 flex-1 p-3">
          {sharedLinks.length === 0 ? (
            <p className="py-6 text-center text-xs text-muted-foreground">
              Chưa có liên kết nào được chia sẻ
            </p>
          ) : (
            <div className="flex flex-col gap-2">
              <span className="text-xs font-medium text-muted-foreground">Liên kết gần đây</span>
              {sharedLinks.map((m) => {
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
            </div>
          )}
        </TabsContent>
      </Tabs>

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
      {!thread.is_group && !isCloud && friendStatus !== "Stranger" && (
        <ContactAliasDialog
          key={thread.id}
          open={aliasDialogOpen}
          onOpenChange={setAliasDialogOpen}
          friendId={thread.id}
          displayName={thread.name || thread.id}
          currentAlias={contactAliases[thread.id] ?? ""}
          onSave={setContactAlias}
        />
      )}
    </aside>
  );
}

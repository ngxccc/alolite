import { useEffect, useRef, useState, type FormEvent } from "react";
import {
  AlertCircle,
  BarChart3,
  Check,
  Clock,
  Loader2,
  Lock,
  Plus,
  Share2,
  Users,
} from "lucide-react";
import { formatIpcError, getIpcClient } from "@/shared/api/ipc";
import {
  MAX_POLL_OPTIONS,
  calculateOptionPercent,
  canLockPoll,
  canViewPollVoters,
  computeNextVoteSelection,
  extractPollMessageAction,
  formatPollActivityLabel,
  formatPollActivityPillText,
  formatPollErrorMessage,
  formatPollExpiry,
  getVotedOptionIds,
  haveSamePollSelection,
  isPollExpired,
  isPollVoteLocked,
  shouldHidePollResults,
  toggleOptionInSelection,
} from "@/shared/domain/polls";
import type { ChatMessage, Thread } from "@/shared/types/ipc.generated";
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
import { Badge } from "@/shared/ui/badge";
import { Button } from "@/shared/ui/button";
import { Input } from "@/shared/ui/input";
import { cn } from "cn";
import { useAuthStore, useContactsStore, usePollStore, fetchPollDetailOnce } from "@/stores";
import { PollVotersDialog } from "./poll-voters-dialog";

interface PollActivityPillProps {
  msg: ChatMessage;
  pollId: number | null;
  senderName: string;
  collapsedCount?: number;
  multipleActors?: boolean;
  onJumpToPrimary?: () => void;
}

export function PollActivityPill({
  msg,
  pollId,
  senderName,
  collapsedCount = 1,
  multipleActors = false,
  onJumpToPrimary,
}: PollActivityPillProps) {
  const poll = usePollStore((s) => (pollId ? s.pollsById[pollId] : undefined));
  const action = extractPollMessageAction(msg);
  const question = poll?.question || (msg.text !== "[Bình chọn]" ? msg.text : "");
  const label = formatPollActivityPillText(
    msg.is_outgoing ? "Bạn" : senderName || msg.sender,
    action,
    question,
    collapsedCount,
    multipleActors,
  );

  return (
    <div className="my-1 flex justify-center px-3">
      <div className="inline-flex max-w-full items-center gap-1.5 rounded-full border border-border/70 bg-muted/60 px-3 py-1 text-xs text-muted-foreground">
        <BarChart3 className="size-3.5 shrink-0 text-primary" aria-hidden="true" />
        <span className="truncate">{label}</span>
        {onJumpToPrimary ? (
          <Button
            type="button"
            variant="link"
            size="xs"
            className="h-auto shrink-0 px-1 py-0 text-xs"
            onClick={onJumpToPrimary}
          >
            Xem
          </Button>
        ) : null}
      </div>
    </div>
  );
}

interface PollCardProps {
  msg: ChatMessage;
  thread: Thread;
  pollId: number | null;
  senderName?: string;
  pollRevisionCount?: number;
}

export function PollCard({
  msg,
  thread,
  pollId,
  senderName,
  pollRevisionCount = 1,
}: PollCardProps) {
  const currentUserUin = useAuthStore((s) => s.uin);
  const contactAliases = useContactsStore((s) => s.contactAliases);
  const poll = usePollStore((s) => (pollId ? s.pollsById[pollId] : undefined));
  const isLoading = usePollStore((s) => (pollId ? Boolean(s.loadingById[pollId]) : false));
  const isPending = usePollStore((s) => (pollId ? Boolean(s.pendingById[pollId]) : false));
  const activity = usePollStore((s) => (pollId ? s.activityById[pollId] : undefined));
  const pollError = usePollStore((s) => (pollId ? (s.errorById[pollId] ?? null) : null));
  const setPending = usePollStore((s) => s.setPending);
  const recordActionFailure = usePollStore((s) => s.recordActionFailure);

  const [newOptionText, setNewOptionText] = useState("");
  const [showAddOption, setShowAddOption] = useState(false);
  const [votersOpen, setVotersOpen] = useState(false);
  const [lockDialogOpen, setLockDialogOpen] = useState(false);
  const [draftSelection, setDraftSelection] = useState<number[] | null>(null);

  const lastRevisionRef = useRef(pollRevisionCount);

  useEffect(() => {
    if (pollId && !poll) {
      void fetchPollDetailOnce(pollId);
    }
  }, [pollId, poll]);

  useEffect(() => {
    if (pollId && pollRevisionCount > lastRevisionRef.current) {
      lastRevisionRef.current = pollRevisionCount;
      void fetchPollDetailOnce(pollId);
    }
  }, [pollId, pollRevisionCount]);

  const canInspectVoters = poll ? canViewPollVoters(poll) : false;
  const isClosedOrExpired = poll ? poll.is_closed || isPollExpired(poll) : false;

  useEffect(() => {
    if (!canInspectVoters && votersOpen) {
      setVotersOpen(false);
    }
  }, [canInspectVoters, votersOpen]);

  useEffect(() => {
    if (isClosedOrExpired && lockDialogOpen) {
      setLockDialogOpen(false);
    }
    if (isClosedOrExpired && draftSelection !== null) {
      setDraftSelection(null);
    }
  }, [isClosedOrExpired, lockDialogOpen, draftSelection]);

  if (!pollId) {
    return (
      <div className="flex w-full flex-col gap-1.5 text-sm">
        <div className="flex items-center gap-1.5 text-xs font-medium text-muted-foreground">
          <BarChart3 className="size-3.5 shrink-0" aria-hidden="true" />
          <span>Bình chọn</span>
        </div>
        <p className="text-foreground">{msg.text || "Bình chọn trong nhóm"}</p>
      </div>
    );
  }

  if (!poll) {
    return (
      <div className="flex w-full flex-col gap-2 py-0.5 text-sm">
        <div className="flex items-center gap-1.5 text-xs font-medium text-muted-foreground">
          <BarChart3 className="size-3.5 shrink-0" aria-hidden="true" />
          <span>Bình chọn</span>
        </div>
        {msg.text ? <p className="font-medium text-foreground">{msg.text}</p> : null}
        {isLoading ? (
          <div className="flex items-center gap-1.5 text-xs text-muted-foreground">
            <Loader2 className="size-3.5 animate-spin" aria-hidden="true" />
            <span>Đang tải chi tiết bình chọn...</span>
          </div>
        ) : pollError ? (
          <div className="flex items-center justify-between gap-2 text-xs text-destructive">
            <span className="flex items-center gap-1">
              <AlertCircle className="size-3.5 shrink-0" aria-hidden="true" />
              {formatPollErrorMessage(pollError)}
            </span>
            <Button
              type="button"
              variant="outline"
              size="xs"
              onClick={() => void fetchPollDetailOnce(pollId)}
            >
              Thử lại
            </Button>
          </div>
        ) : (
          <Button
            type="button"
            variant="outline"
            size="xs"
            className="w-fit"
            onClick={() => void fetchPollDetailOnce(pollId)}
          >
            Tải bình chọn
          </Button>
        )}
      </div>
    );
  }

  const expiryLabel = formatPollExpiry(poll.expired_time);
  const hideResults = shouldHidePollResults(poll);
  const voteLocked = isPollVoteLocked(poll);
  const serverVotedIds = getVotedOptionIds(poll);
  const hasVoted = serverVotedIds.length > 0;
  const activeSelection = poll.allow_multi_choices
    ? (draftSelection ?? serverVotedIds)
    : serverVotedIds;
  const hasBatchChanges =
    poll.allow_multi_choices &&
    draftSelection !== null &&
    !haveSamePollSelection(draftSelection, serverVotedIds);
  const anonymousLocked = poll.is_anonymous && hasVoted && !isClosedOrExpired;
  const canLock = canLockPoll(poll, currentUserUin, thread);
  const canAddOption =
    poll.allow_add_new_option && !isClosedOrExpired && poll.options.length < MAX_POLL_OPTIONS;
  const showActivityStrip = Boolean(activity && activity.action !== "created");

  const handleToggleOption = async (optionId: number) => {
    if (voteLocked || isPending) return;
    if (poll.allow_multi_choices) {
      const base = draftSelection ?? serverVotedIds;
      const next = toggleOptionInSelection(base, optionId);
      setDraftSelection(haveSamePollSelection(next, serverVotedIds) ? null : next);
      return;
    }
    const nextSelection = computeNextVoteSelection(poll, optionId);
    setPending(poll.poll_id, true);
    try {
      await getIpcClient().votePoll(poll.poll_id, nextSelection);
    } catch (err) {
      recordActionFailure(poll.poll_id, formatPollErrorMessage(formatIpcError(err)));
    } finally {
      setPending(poll.poll_id, false);
    }
  };

  const handleConfirmBatchVote = async () => {
    if (!draftSelection || !hasBatchChanges || voteLocked || isPending) return;
    setPending(poll.poll_id, true);
    try {
      await getIpcClient().votePoll(poll.poll_id, draftSelection);
      setDraftSelection(null);
    } catch (err) {
      recordActionFailure(poll.poll_id, formatPollErrorMessage(formatIpcError(err)));
    } finally {
      setPending(poll.poll_id, false);
    }
  };

  const handleAddOptionSubmit = async (e: FormEvent<HTMLFormElement>) => {
    e.preventDefault();
    if (!canAddOption || isPending) return;
    const clean = newOptionText.trim();
    if (!clean) return;
    setPending(poll.poll_id, true);
    try {
      await getIpcClient().addPollOption(poll.poll_id, [clean], activeSelection);
      setNewOptionText("");
      setShowAddOption(false);
      setDraftSelection(null);
    } catch (err) {
      recordActionFailure(poll.poll_id, formatPollErrorMessage(formatIpcError(err)));
    } finally {
      setPending(poll.poll_id, false);
    }
  };

  const handleSharePoll = async () => {
    if (isClosedOrExpired || isPending) return;
    setPending(poll.poll_id, true);
    try {
      await getIpcClient().sharePoll(poll.poll_id);
    } catch (err) {
      recordActionFailure(poll.poll_id, formatPollErrorMessage(formatIpcError(err)));
    } finally {
      setPending(poll.poll_id, false);
    }
  };

  const handleConfirmLock = async () => {
    if (!canLock || isPending) return;
    setPending(poll.poll_id, true);
    try {
      await getIpcClient().lockPoll(poll.poll_id);
      setLockDialogOpen(false);
    } catch (err) {
      recordActionFailure(poll.poll_id, formatPollErrorMessage(formatIpcError(err)));
    } finally {
      setPending(poll.poll_id, false);
    }
  };

  const creatorMember = poll.creator
    ? thread.presentation.members.find((m) => m.id === poll.creator)
    : undefined;
  const creatorLabel =
    poll.creator && currentUserUin && poll.creator === currentUserUin
      ? "Bạn"
      : (poll.creator && contactAliases[poll.creator]) ||
        creatorMember?.name ||
        (msg.is_outgoing ? "Bạn" : senderName || msg.sender || poll.creator || "Thành viên");

  return (
    <div className="flex w-full flex-col gap-2.5 text-sm">
      <div className="flex items-start justify-between gap-2">
        <div className="flex min-w-0 flex-col gap-0.5">
          <div className="flex items-center gap-1.5 text-[11px] font-medium text-muted-foreground">
            <BarChart3 className="size-3.5 shrink-0" aria-hidden="true" />
            <span>Bình chọn</span>
            {poll.is_anonymous ? <span>· Ẩn danh</span> : null}
            {poll.allow_multi_choices ? <span>· Chọn nhiều</span> : null}
          </div>
          <h4 className="font-semibold text-foreground">{poll.question}</h4>
          <p className="text-[11px] text-muted-foreground">
            Tạo bởi {creatorLabel}
            {msg.time ? ` · ${msg.time}` : ""}
          </p>
        </div>

        {poll.is_closed ? (
          <Badge variant="secondary" className="shrink-0 gap-1">
            <Lock className="size-3" aria-hidden="true" />
            Đã khóa
          </Badge>
        ) : null}
      </div>

      {expiryLabel ? (
        <div className="flex items-center gap-1 text-[11px] text-muted-foreground tabular-nums">
          <Clock className="size-3 shrink-0" aria-hidden="true" />
          <span>{expiryLabel}</span>
        </div>
      ) : null}

      {showActivityStrip && activity ? (
        <div className="rounded-md bg-muted/60 px-2 py-1 text-[11px] text-muted-foreground">
          {formatPollActivityLabel(activity)}
        </div>
      ) : null}

      <div className="flex flex-col gap-1.5">
        {poll.options.map((opt) => {
          const isSelected = activeSelection.includes(opt.option_id);
          const percent = hideResults ? 0 : calculateOptionPercent(opt.votes, poll.total_votes);
          return (
            <Button
              key={opt.option_id}
              type="button"
              variant="ghost"
              disabled={voteLocked || isPending}
              onClick={() => void handleToggleOption(opt.option_id)}
              aria-pressed={isSelected}
              className={cn(
                "relative flex h-auto w-full items-center justify-between gap-2 overflow-hidden rounded-md border px-2.5 py-2 text-left font-normal transition",
                isSelected
                  ? "border-primary/60 bg-primary/10 text-foreground hover:bg-primary/20 dark:bg-primary/15 dark:hover:bg-primary/25"
                  : "border-border/80 bg-background/70 text-foreground hover:border-foreground/30 hover:bg-background/95 dark:border-border dark:bg-background/60 dark:hover:border-foreground/30 dark:hover:bg-background/90",
                (voteLocked || isPending) && "cursor-not-allowed opacity-75",
              )}
            >
              <span
                aria-hidden="true"
                style={{ width: `${percent}%` }}
                className={cn(
                  "pointer-events-none absolute inset-y-0 left-0 transition-[width]",
                  isSelected ? "bg-primary/20" : "bg-muted/70",
                )}
              />
              <span className="relative z-10 flex min-w-0 items-center gap-2">
                <span
                  className={cn(
                    "flex size-4 shrink-0 items-center justify-center border",
                    poll.allow_multi_choices ? "rounded-sm" : "rounded-full",
                    isSelected
                      ? "border-primary bg-primary text-primary-foreground"
                      : "border-muted-foreground/40 bg-background",
                  )}
                >
                  {isSelected ? <Check className="size-2.5" aria-hidden="true" /> : null}
                </span>
                <span title={opt.content} className="truncate text-xs font-medium">
                  {opt.content}
                </span>
              </span>
              <span className="relative z-10 shrink-0 text-[11px] text-muted-foreground tabular-nums">
                {hideResults ? "Ẩn" : `${opt.votes} (${percent}%)`}
              </span>
            </Button>
          );
        })}
      </div>

      {hasBatchChanges ? (
        <div className="flex items-center justify-end gap-1.5 pt-0.5">
          <Button
            type="button"
            variant="ghost"
            size="xs"
            disabled={isPending}
            onClick={() => setDraftSelection(null)}
          >
            Hủy
          </Button>
          <Button
            type="button"
            variant="default"
            size="xs"
            disabled={isPending}
            onClick={() => void handleConfirmBatchVote()}
          >
            {isPending ? <Loader2 className="size-3 animate-spin" aria-hidden="true" /> : null}
            Xác nhận ({activeSelection.length})
          </Button>
        </div>
      ) : null}

      {anonymousLocked ? (
        <div className="flex items-center gap-1 text-[11px] text-muted-foreground">
          <Lock className="size-3 shrink-0" aria-hidden="true" />
          <span>Không thể thay đổi lựa chọn trong bình chọn ẩn danh</span>
        </div>
      ) : null}

      {canAddOption ? (
        showAddOption ? (
          <form
            onSubmit={(e) => void handleAddOptionSubmit(e)}
            className="flex items-center gap-1.5"
          >
            <Input
              aria-label="Nhập phương án mới"
              value={newOptionText}
              onChange={(e) => setNewOptionText(e.target.value)}
              placeholder="Nhập phương án mới..."
              disabled={isPending}
              className="h-8 text-xs"
            />
            <Button type="submit" size="xs" disabled={isPending || !newOptionText.trim()}>
              Thêm
            </Button>
            <Button
              type="button"
              variant="ghost"
              size="xs"
              disabled={isPending}
              onClick={() => {
                setShowAddOption(false);
                setNewOptionText("");
              }}
            >
              Hủy
            </Button>
          </form>
        ) : (
          <Button
            type="button"
            variant="ghost"
            size="xs"
            className="w-fit px-1.5 text-xs text-muted-foreground hover:text-foreground"
            disabled={isPending}
            onClick={() => setShowAddOption(true)}
          >
            <Plus className="size-3.5" aria-hidden="true" />
            Thêm phương án
          </Button>
        )
      ) : null}

      {pollError && !lockDialogOpen ? (
        <p role="alert" className="flex items-center gap-1 text-xs text-destructive">
          <AlertCircle className="size-3.5 shrink-0" aria-hidden="true" />
          <span>{formatPollErrorMessage(pollError)}</span>
        </p>
      ) : null}

      <div className="flex items-center justify-between gap-2 border-t border-border/70 pt-2 text-xs text-muted-foreground">
        <span className="tabular-nums">
          {hideResults ? "Ẩn kết quả khi chưa bình chọn" : `${poll.total_votes} lượt bình chọn`}
        </span>
        <div className="flex items-center gap-1">
          {isPending ? (
            <Loader2 className="size-3.5 animate-spin text-muted-foreground" aria-hidden="true" />
          ) : null}
          {canInspectVoters ? (
            <Button
              type="button"
              variant="ghost"
              size="xs"
              className="h-6 px-1.5 text-xs"
              onClick={() => setVotersOpen(true)}
            >
              <Users className="size-3" aria-hidden="true" />
              Người chọn
            </Button>
          ) : null}
          {!isClosedOrExpired ? (
            <Button
              type="button"
              variant="ghost"
              size="xs"
              aria-label="Chia sẻ bình chọn"
              className="h-6 px-1.5 text-xs"
              disabled={isPending}
              onClick={() => void handleSharePoll()}
            >
              <Share2 className="size-3" aria-hidden="true" />
            </Button>
          ) : null}
          {canLock ? (
            <Button
              type="button"
              variant="ghost"
              size="xs"
              className="h-6 px-1.5 text-xs text-destructive hover:text-destructive"
              disabled={isPending}
              onClick={() => setLockDialogOpen(true)}
            >
              <Lock className="size-3" aria-hidden="true" />
              Khóa
            </Button>
          ) : null}
        </div>
      </div>

      {canInspectVoters ? (
        <PollVotersDialog
          open={votersOpen}
          onOpenChange={setVotersOpen}
          poll={poll}
          thread={thread}
        />
      ) : null}

      <AlertDialog open={lockDialogOpen} onOpenChange={setLockDialogOpen}>
        <AlertDialogContent size="sm">
          <AlertDialogHeader>
            <AlertDialogTitle>Khóa bình chọn?</AlertDialogTitle>
            <AlertDialogDescription>
              Sau khi khóa, các thành viên trong nhóm sẽ không thể tiếp tục bình chọn hoặc thêm
              phương án mới.
            </AlertDialogDescription>
          </AlertDialogHeader>
          {pollError ? (
            <p role="alert" className="flex items-center gap-1 text-xs text-destructive">
              <AlertCircle className="size-3.5 shrink-0" aria-hidden="true" />
              <span>{formatPollErrorMessage(pollError)}</span>
            </p>
          ) : null}
          <AlertDialogFooter>
            <AlertDialogCancel disabled={isPending}>Hủy</AlertDialogCancel>
            <AlertDialogAction
              variant="destructive"
              disabled={isPending}
              onClick={() => void handleConfirmLock()}
            >
              Khóa bình chọn
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </div>
  );
}

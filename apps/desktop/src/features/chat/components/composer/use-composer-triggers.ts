import { useEffect, useRef, useState } from "react";
import type { Editor } from "@tiptap/react";
import { plainRangeToPmRange } from "@/features/chat/utils/composer-formatting";
import {
  applyMentionSelection,
  buildMentionCandidates,
  findActiveMentionTrigger,
  type ActiveMentionTrigger,
  type MentionCandidate,
  type PendingComposerMention,
} from "@/features/chat/utils/composer-mentions";
import {
  applyQuickMessageSelection,
  filterQuickMessageCandidates,
  findActiveQuickMessageTrigger,
  type ActiveQuickMessageTrigger,
} from "@/features/chat/utils/composer-quick-messages";
import { getIpcClient } from "@/shared/api/ipc";
import type { QuickMessageItem, Thread } from "@/shared/types/ipc.generated";

interface UseComposerTriggersOptions {
  thread: Thread;
  currentUserUin: string;
  suggestMentionsEnabled: boolean;
  quickMessagesEnabled: boolean;
  quickMessages: readonly QuickMessageItem[];
  pendingMentions: readonly PendingComposerMention[];
  setPendingMentions: (next: readonly PendingComposerMention[]) => void;
}

export function useComposerTriggers({
  thread,
  currentUserUin,
  suggestMentionsEnabled,
  quickMessagesEnabled,
  quickMessages,
  pendingMentions,
  setPendingMentions,
}: UseComposerTriggersOptions) {
  const [mentionTrigger, setMentionTrigger] = useState<ActiveMentionTrigger | null>(null);
  const [mentionIndex, setMentionIndex] = useState(0);
  const [dismissedTriggerStart, setDismissedTriggerStart] = useState<number | null>(null);
  const [qmTrigger, setQmTrigger] = useState<ActiveQuickMessageTrigger | null>(null);
  const [qmIndex, setQmIndex] = useState(0);
  const [dismissedQmStart, setDismissedQmStart] = useState<number | null>(null);
  const requestedRosterRef = useRef<Set<string>>(new Set());

  const canSuggestMentions = thread.is_group && suggestMentionsEnabled;
  const mentionCandidates =
    canSuggestMentions && mentionTrigger && dismissedTriggerStart !== mentionTrigger.start
      ? buildMentionCandidates(thread.presentation.members, currentUserUin, mentionTrigger.query)
      : [];
  const isMentionPopupOpen = mentionCandidates.length > 0;
  const activeMentionIndex =
    mentionCandidates.length > 0 ? Math.min(mentionIndex, mentionCandidates.length - 1) : 0;

  const canSuggestQuickMessages = quickMessagesEnabled && quickMessages.length > 0;
  const qmCandidates =
    !isMentionPopupOpen &&
    canSuggestQuickMessages &&
    qmTrigger &&
    dismissedQmStart !== qmTrigger.start
      ? filterQuickMessageCandidates(quickMessages, qmTrigger.query)
      : [];
  const isQmPopupOpen = qmCandidates.length > 0;
  const activeQmIndex = qmCandidates.length > 0 ? Math.min(qmIndex, qmCandidates.length - 1) : 0;

  useEffect(() => {
    setMentionTrigger(null);
    setMentionIndex(0);
    setDismissedTriggerStart(null);
    setQmTrigger(null);
    setQmIndex(0);
    setDismissedQmStart(null);
  }, [thread.id]);

  useEffect(() => {
    if (
      canSuggestMentions &&
      mentionTrigger &&
      thread.presentation.members.length === 0 &&
      !requestedRosterRef.current.has(thread.id)
    ) {
      requestedRosterRef.current.add(thread.id);
      void (getIpcClient().isTauriRuntime()
        ? getIpcClient().loadGroupHistory(thread.id, true, thread.messages.length, false)
        : Promise.resolve());
    }
  }, [
    canSuggestMentions,
    mentionTrigger,
    thread.id,
    thread.messages.length,
    thread.presentation.members.length,
  ]);

  const resetTriggers = () => {
    setMentionTrigger(null);
    setMentionIndex(0);
    setDismissedTriggerStart(null);
    setQmTrigger(null);
    setQmIndex(0);
    setDismissedQmStart(null);
  };

  const resetQmTrigger = () => {
    setQmTrigger(null);
    setQmIndex(0);
    setDismissedQmStart(null);
  };

  const syncTriggers = (val: string, caret: number) => {
    if (canSuggestMentions) {
      const nextTrigger = findActiveMentionTrigger(val, caret);
      setMentionTrigger(nextTrigger);
      setMentionIndex(0);
      if (!nextTrigger || nextTrigger.start !== dismissedTriggerStart) {
        setDismissedTriggerStart(null);
      }
    } else {
      setMentionTrigger(null);
    }
    const nextQm = canSuggestQuickMessages ? findActiveQuickMessageTrigger(val, caret) : null;
    setQmTrigger(nextQm);
    setQmIndex(0);
    if (!nextQm || nextQm.start !== dismissedQmStart) {
      setDismissedQmStart(null);
    }
  };

  const handleSelectMention = (editor: Editor, candidate: MentionCandidate) => {
    if (!mentionTrigger) return;
    const plainText = editor.state.doc.textBetween(0, editor.state.doc.content.size, "\n", "\n");
    const result = applyMentionSelection(plainText, mentionTrigger, candidate, pendingMentions);
    const inserted = result.text.slice(
      mentionTrigger.start,
      result.text.length - (plainText.length - mentionTrigger.end),
    );
    const range = plainRangeToPmRange(editor.state.doc, mentionTrigger.start, mentionTrigger.end);
    setPendingMentions(result.mentions);
    editor.chain().focus().insertContentAt(range, inserted).run();
    setMentionTrigger(null);
    setMentionIndex(0);
    setDismissedTriggerStart(null);
  };

  const handleSelectQuickMessage = (editor: Editor, item: QuickMessageItem) => {
    if (!qmTrigger) return;
    const plainText = editor.state.doc.textBetween(0, editor.state.doc.content.size, "\n", "\n");
    const result = applyQuickMessageSelection(plainText, qmTrigger, item);
    const inserted = result.text.slice(
      qmTrigger.start,
      result.text.length - (plainText.length - qmTrigger.end),
    );
    const range = plainRangeToPmRange(editor.state.doc, qmTrigger.start, qmTrigger.end);
    editor.chain().focus().insertContentAt(range, inserted).run();
    resetQmTrigger();
  };

  const handleTriggerKeyDown = (editor: Editor, e: globalThis.KeyboardEvent): boolean => {
    if (isMentionPopupOpen) {
      if (e.key === "ArrowDown") {
        e.preventDefault();
        setMentionIndex((prev) => (prev + 1) % mentionCandidates.length);
        return true;
      }
      if (e.key === "ArrowUp") {
        e.preventDefault();
        setMentionIndex((prev) => (prev - 1 + mentionCandidates.length) % mentionCandidates.length);
        return true;
      }
      if (e.key === "Enter" || e.key === "Tab") {
        const chosen = mentionCandidates[activeMentionIndex];
        if (chosen) {
          e.preventDefault();
          handleSelectMention(editor, chosen);
          return true;
        }
      }
      if (e.key === "Escape") {
        e.preventDefault();
        if (mentionTrigger) {
          setDismissedTriggerStart(mentionTrigger.start);
        }
        setMentionTrigger(null);
        return true;
      }
    }

    if (isQmPopupOpen) {
      if (e.key === "ArrowDown") {
        e.preventDefault();
        setQmIndex((prev) => (prev + 1) % qmCandidates.length);
        return true;
      }
      if (e.key === "ArrowUp") {
        e.preventDefault();
        setQmIndex((prev) => (prev - 1 + qmCandidates.length) % qmCandidates.length);
        return true;
      }
      if (e.key === "Enter" || e.key === "Tab") {
        const chosen = qmCandidates[activeQmIndex];
        if (chosen) {
          e.preventDefault();
          handleSelectQuickMessage(editor, chosen);
          return true;
        }
      }
      if (e.key === "Escape") {
        e.preventDefault();
        if (qmTrigger) {
          setDismissedQmStart(qmTrigger.start);
        }
        setQmTrigger(null);
        return true;
      }
    }

    return false;
  };

  return {
    mentionCandidates,
    isMentionPopupOpen,
    activeMentionIndex,
    setMentionIndex,
    qmCandidates,
    isQmPopupOpen,
    activeQmIndex,
    setQmIndex,
    syncTriggers,
    resetTriggers,
    resetQmTrigger,
    handleSelectMention,
    handleSelectQuickMessage,
    handleTriggerKeyDown,
  };
}

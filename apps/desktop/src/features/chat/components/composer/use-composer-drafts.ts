import { useEffect, useLayoutEffect, useRef, type Dispatch, type SetStateAction } from "react";
import type { Editor } from "@tiptap/core";
import { EditorState } from "@tiptap/pm/state";
import { richTextToTiptapJson } from "@/features/chat/utils/composer-formatting";
import type { PendingComposerMention } from "@/features/chat/utils/composer-mentions";
import type { ChatMessage } from "@/shared/types/ipc.generated";
import { useChatStore } from "@/stores";

interface UseComposerDraftsOptions {
  threadId: string;
  editor: Editor;
  text: string;
  pendingMentions: readonly PendingComposerMention[];
  replyingTo: ChatMessage | null;
  draftThreadId: string;
  upsertThreadDraft: ReturnType<typeof useChatStore.getState>["upsertThreadDraft"];
  setDraftThreadId: Dispatch<SetStateAction<string>>;
  setText: Dispatch<SetStateAction<string>>;
  setPendingMentions: Dispatch<SetStateAction<readonly PendingComposerMention[]>>;
  onThreadSwitched: () => void;
}

export function useComposerDrafts({
  threadId,
  editor,
  text,
  pendingMentions,
  replyingTo,
  draftThreadId,
  upsertThreadDraft,
  setDraftThreadId,
  setText,
  setPendingMentions,
  onThreadSwitched,
}: UseComposerDraftsOptions) {
  const pendingDraftRef = useRef<{
    threadId: string;
    draft: Parameters<typeof upsertThreadDraft>[1];
  } | null>(null);
  const draftFlushTimerRef = useRef<number | null>(null);
  const prevThreadIdRef = useRef(threadId);

  const flushPendingDraft = () => {
    if (draftFlushTimerRef.current !== null) {
      window.clearTimeout(draftFlushTimerRef.current);
      draftFlushTimerRef.current = null;
    }
    const pending = pendingDraftRef.current;
    if (!pending) return;
    pendingDraftRef.current = null;
    upsertThreadDraft(pending.threadId, pending.draft);
  };

  useLayoutEffect(() => {
    if (prevThreadIdRef.current === threadId) return;
    prevThreadIdRef.current = threadId;

    // Persist any debounced draft for the previous thread before loading the next thread's draft.
    flushPendingDraft();

    const nextDraft = useChatStore.getState().draftsByThread[threadId];
    const nextText = nextDraft?.text ?? "";
    const nextMentions = nextDraft?.pendingMentions ? [...nextDraft.pendingMentions] : [];

    setDraftThreadId(threadId);
    setText(nextText);
    setPendingMentions(nextMentions);
    onThreadSwitched();

    if (!editor.isDestroyed) {
      const nextDoc = editor.schema.nodeFromJSON(richTextToTiptapJson(nextText));
      const freshState = EditorState.create({
        doc: nextDoc,
        plugins: editor.state.plugins,
      });
      editor.view.updateState(freshState);
    }
  }, [threadId, editor]);

  useEffect(() => {
    const onBeforeUnload = () => flushPendingDraft();
    window.addEventListener("beforeunload", onBeforeUnload);
    return () => {
      window.removeEventListener("beforeunload", onBeforeUnload);
      flushPendingDraft();
    };
  }, [upsertThreadDraft]);

  useEffect(() => {
    if (draftThreadId !== threadId) return;
    if (draftFlushTimerRef.current !== null) {
      window.clearTimeout(draftFlushTimerRef.current);
      draftFlushTimerRef.current = null;
    }

    const nextDraft: Parameters<typeof upsertThreadDraft>[1] = {
      text,
      replyToId: replyingTo?.id ?? null,
      replyTo: replyingTo,
      pendingMentions,
    };

    if (!text.trim() && !replyingTo && pendingMentions.length === 0) {
      pendingDraftRef.current = null;
      upsertThreadDraft(threadId, nextDraft);
      return;
    }

    pendingDraftRef.current = { threadId, draft: nextDraft };
    draftFlushTimerRef.current = window.setTimeout(() => {
      draftFlushTimerRef.current = null;
      const pending = pendingDraftRef.current;
      if (!pending) return;
      pendingDraftRef.current = null;
      upsertThreadDraft(pending.threadId, pending.draft);
    }, 300);
  }, [draftThreadId, threadId, text, pendingMentions, replyingTo, upsertThreadDraft]);
}

import { lazy, Suspense } from "react";
import type { Editor } from "@tiptap/core";
import { CreatePollDialog } from "@/shared/components/create-poll-dialog";
import type { Thread } from "@/shared/types/ipc.generated";
import type { PendingAttachment } from "@/stores";
import { BankCardDialog } from "../bank-card-dialog";
import { ContactCardDialog } from "../contact-card-dialog";

const AnnotationEditorModal = lazy(() =>
  import("../annotation-editor-modal").then((m) => ({ default: m.AnnotationEditorModal })),
);

interface ComposerDialogsProps {
  thread: Thread;
  editor: Editor;
  text: string;
  annotationEditorOpen: boolean;
  pendingUpload: PendingAttachment | null;
  createPollOpen: boolean;
  bankCardOpen: boolean;
  contactCardOpen: boolean;
  onConfirmAnnotation: (next: PendingAttachment) => void;
  onCloseAnnotation: () => void;
  onCreatePollOpenChange: (open: boolean) => void;
  onBankCardOpenChange: (open: boolean) => void;
  onContactCardOpenChange: (open: boolean) => void;
}

export function ComposerDialogs({
  thread,
  editor,
  text,
  annotationEditorOpen,
  pendingUpload,
  createPollOpen,
  bankCardOpen,
  contactCardOpen,
  onConfirmAnnotation,
  onCloseAnnotation,
  onCreatePollOpenChange,
  onBankCardOpenChange,
  onContactCardOpenChange,
}: ComposerDialogsProps) {
  return (
    <>
      {annotationEditorOpen && pendingUpload && pendingUpload.previewUrl ? (
        <Suspense fallback={null}>
          <AnnotationEditorModal
            open={annotationEditorOpen}
            attachment={pendingUpload}
            onConfirm={onConfirmAnnotation}
            onInsertOcrText={(extracted) => {
              const hasText = text.trim().length > 0;
              const payload = hasText ? `\n${extracted}` : extracted;
              editor.chain().focus("end").insertContent(payload).run();
              window.requestAnimationFrame(() => {
                editor.commands.focus("end");
              });
            }}
            onClose={onCloseAnnotation}
          />
        </Suspense>
      ) : null}

      {thread.is_group ? (
        <CreatePollDialog
          open={createPollOpen}
          onOpenChange={onCreatePollOpenChange}
          groupId={thread.id}
          groupName={thread.name}
        />
      ) : null}

      <BankCardDialog
        open={bankCardOpen}
        onOpenChange={onBankCardOpenChange}
        threadId={thread.id}
        isGroup={thread.is_group}
        threadName={thread.name || thread.id}
      />

      <ContactCardDialog
        open={contactCardOpen}
        onOpenChange={onContactCardOpenChange}
        threadId={thread.id}
        isGroup={thread.is_group}
        threadName={thread.name || thread.id}
      />
    </>
  );
}

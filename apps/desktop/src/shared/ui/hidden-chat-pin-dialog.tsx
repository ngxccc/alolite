import { useState } from "react";
import { getIpcClient } from "@/shared/api/ipc";
import {
  executeHiddenChatPinAction,
  getHiddenChatPinCopy,
  type HiddenChatPinMode,
} from "@/shared/domain/hidden-chat-pin";
import { Button } from "./button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "./dialog";
import { Label } from "./label";
import { PinOtpInput } from "./pin-otp-input";

export interface HiddenChatPinDialogProps {
  mode: HiddenChatPinMode | null;
  onOpenChange: (open: boolean) => void;
  onSuccess: (mode: HiddenChatPinMode) => void;
}

export function HiddenChatPinDialog({ mode, onOpenChange, onSuccess }: HiddenChatPinDialogProps) {
  const [currentPin, setCurrentPin] = useState("");
  const [pin, setPin] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);

  const resetForm = () => {
    setCurrentPin("");
    setPin("");
    setError(null);
  };

  const close = () => {
    if (submitting) return;
    resetForm();
    onOpenChange(false);
  };

  const handleConfirm = async () => {
    if (!mode || submitting) return;
    setSubmitting(true);
    try {
      const result = await executeHiddenChatPinAction(
        mode,
        { currentPin, pin },
        {
          verifyPin: (
            ...args: Parameters<ReturnType<typeof getIpcClient>["verifyHiddenChatPin"]>
          ) => getIpcClient().verifyHiddenChatPin(...args),
          setPin: (...args: Parameters<ReturnType<typeof getIpcClient>["setHiddenChatPin"]>) =>
            getIpcClient().setHiddenChatPin(...args),
          resetPin: (...args: Parameters<ReturnType<typeof getIpcClient>["resetHiddenChatPin"]>) =>
            getIpcClient().resetHiddenChatPin(...args),
        },
      );
      if (!result.ok) {
        setError(result.error);
        return;
      }
      const completedMode = mode;
      resetForm();
      onOpenChange(false);
      onSuccess(completedMode);
    } finally {
      setSubmitting(false);
    }
  };

  const copy = mode ? getHiddenChatPinCopy(mode) : null;

  return (
    <Dialog
      open={Boolean(mode)}
      onOpenChange={(open) => {
        if (!open) close();
      }}
    >
      <DialogContent className="sm:max-w-sm">
        <DialogHeader>
          <DialogTitle>{copy?.title ?? ""}</DialogTitle>
          <DialogDescription>{copy?.description ?? ""}</DialogDescription>
        </DialogHeader>
        <div className="flex flex-col items-center gap-4 py-2">
          {copy?.needsCurrentPin && (
            <div className="flex flex-col items-center gap-2">
              <Label htmlFor="hidden-chat-current-pin" className="text-xs text-muted-foreground">
                Mã PIN hiện tại
              </Label>
              <PinOtpInput
                id="hidden-chat-current-pin"
                value={currentPin}
                disabled={submitting}
                invalid={Boolean(error)}
                autoFocus
                onChange={(value) => {
                  setCurrentPin(value);
                  setError(null);
                }}
                onSubmit={mode === "reset" ? () => void handleConfirm() : undefined}
              />
            </div>
          )}
          {copy?.needsNewPin && (
            <div className="flex flex-col items-center gap-2">
              {copy.newPinLabel && (
                <Label htmlFor="hidden-chat-new-pin" className="text-xs text-muted-foreground">
                  {copy.newPinLabel}
                </Label>
              )}
              <PinOtpInput
                id={copy.newPinLabel ? "hidden-chat-new-pin" : undefined}
                value={pin}
                disabled={submitting}
                invalid={Boolean(error)}
                autoFocus={!copy.needsCurrentPin}
                onChange={(value) => {
                  setPin(value);
                  setError(null);
                }}
                onSubmit={() => void handleConfirm()}
              />
            </div>
          )}
          {error && <p className="text-center text-xs text-destructive">{error}</p>}
        </div>
        <DialogFooter>
          <Button variant="outline" disabled={submitting} onClick={close}>
            Hủy
          </Button>
          <Button
            variant={copy?.destructive ? "destructive" : "default"}
            disabled={submitting}
            onClick={() => void handleConfirm()}
          >
            {copy?.confirmLabel ?? "Xác nhận"}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

import { useState } from "react";
import { REGEXP_ONLY_DIGITS } from "input-otp";
import { formatIpcError, getIpcClient } from "@/shared/api/ipc";
import { Button } from "@/shared/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/shared/ui/dialog";
import { InputOTP, InputOTPGroup, InputOTPSlot } from "@/shared/ui/input-otp";
import { Label } from "@/shared/ui/label";
import { formatTwoFactorOtpPrompt, validateTwoFactorOtp } from "../account-privacy";

const OTP_SLOTS = 6;

export interface TwoFactorOtpChallenge {
  targetEnabled: boolean;
  message: string | null;
  maskedTarget: string | null;
  expiresInSec: number | null;
}

export interface TwoFactorOtpDialogProps {
  challenge: TwoFactorOtpChallenge | null;
  onOpenChange: (open: boolean) => void;
  onCompleted: (enabled: boolean) => void;
}

export function TwoFactorOtpDialog({
  challenge,
  onOpenChange,
  onCompleted,
}: TwoFactorOtpDialogProps) {
  const [otp, setOtp] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);
  const [resending, setResending] = useState(false);

  const resetForm = () => {
    setOtp("");
    setError(null);
  };

  const close = () => {
    if (submitting || resending) return;
    resetForm();
    onOpenChange(false);
  };

  const handleConfirm = async () => {
    if (!challenge || submitting || resending) return;
    const validation = validateTwoFactorOtp(otp);
    if (!validation.ok) {
      setError(validation.error);
      return;
    }
    setSubmitting(true);
    setError(null);
    try {
      const outcome = await getIpcClient().updateTwoFactorSetting(
        challenge.targetEnabled,
        validation.code,
      );
      if (outcome.status === "completed") {
        resetForm();
        onOpenChange(false);
        onCompleted(outcome.enabled);
      } else {
        setError(outcome.message || "Mã OTP chưa hợp lệ, vui lòng thử lại.");
      }
    } catch (err) {
      setError(formatIpcError(err));
    } finally {
      setSubmitting(false);
    }
  };

  const handleResend = async () => {
    if (!challenge || submitting || resending) return;
    setResending(true);
    setError(null);
    try {
      const outcome = await getIpcClient().updateTwoFactorSetting(challenge.targetEnabled, null);
      if (outcome.status === "completed") {
        resetForm();
        onOpenChange(false);
        onCompleted(outcome.enabled);
      } else {
        setOtp("");
      }
    } catch (err) {
      setError(formatIpcError(err));
    } finally {
      setResending(false);
    }
  };

  const description = challenge
    ? formatTwoFactorOtpPrompt(challenge.targetEnabled, challenge.maskedTarget, challenge.message)
    : "";

  return (
    <Dialog
      open={Boolean(challenge)}
      onOpenChange={(open) => {
        if (!open) close();
      }}
    >
      <DialogContent className="sm:max-w-sm">
        <DialogHeader>
          <DialogTitle>Xác thực mã OTP (2FA)</DialogTitle>
          <DialogDescription>{description}</DialogDescription>
        </DialogHeader>
        <div className="flex flex-col items-center gap-3 py-2">
          <Label htmlFor="two-factor-otp-input" className="text-xs text-muted-foreground">
            Nhập mã OTP 6 chữ số
          </Label>
          <InputOTP
            id="two-factor-otp-input"
            maxLength={OTP_SLOTS}
            pattern={REGEXP_ONLY_DIGITS}
            inputMode="numeric"
            value={otp}
            disabled={submitting || resending}
            autoFocus
            aria-invalid={Boolean(error) || undefined}
            onChange={(value) => {
              setOtp(value);
              setError(null);
            }}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                e.preventDefault();
                void handleConfirm();
              }
            }}
          >
            <InputOTPGroup aria-invalid={Boolean(error) || undefined}>
              {Array.from({ length: OTP_SLOTS }, (_, index) => (
                <InputOTPSlot
                  key={index}
                  index={index}
                  aria-invalid={Boolean(error) || undefined}
                  className="size-10 text-base font-medium tabular-nums"
                />
              ))}
            </InputOTPGroup>
          </InputOTP>
          {challenge?.expiresInSec ? (
            <p className="text-xs text-muted-foreground tabular-nums">
              Mã có hiệu lực trong khoảng {challenge.expiresInSec} giây.
            </p>
          ) : null}
          {error ? <p className="text-center text-xs text-destructive">{error}</p> : null}
          <Button
            type="button"
            variant="ghost"
            size="sm"
            disabled={submitting || resending}
            onClick={() => void handleResend()}
          >
            {resending ? "Đang gửi lại mã…" : "Gửi lại mã OTP"}
          </Button>
        </div>
        <DialogFooter>
          <Button variant="outline" disabled={submitting || resending} onClick={close}>
            Hủy
          </Button>
          <Button disabled={submitting || resending} onClick={() => void handleConfirm()}>
            {submitting ? "Đang xác thực…" : "Xác nhận"}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

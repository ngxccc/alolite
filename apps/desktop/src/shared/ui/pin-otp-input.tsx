import { useState } from "react";
import { REGEXP_ONLY_DIGITS } from "input-otp";
import { Eye, EyeOff } from "lucide-react";
import { Button } from "@/shared/ui/button";
import { InputOTP, InputOTPGroup, InputOTPSlot } from "@/shared/ui/input-otp";
import { cn } from "cn";

const PIN_LENGTH = 4;

interface PinOtpInputProps {
  id?: string;
  value: string;
  onChange: (value: string) => void;
  onSubmit?: () => void;
  disabled?: boolean;
  autoFocus?: boolean;
  invalid?: boolean;
  className?: string;
}

export function PinOtpInput({
  id,
  value,
  onChange,
  onSubmit,
  disabled = false,
  autoFocus = false,
  invalid = false,
  className,
}: PinOtpInputProps) {
  const [masked, setMasked] = useState(true);

  return (
    <div className={cn("flex items-center justify-center gap-2", className)}>
      <InputOTP
        id={id}
        maxLength={PIN_LENGTH}
        pattern={REGEXP_ONLY_DIGITS}
        inputMode="numeric"
        value={value}
        onChange={onChange}
        disabled={disabled}
        autoFocus={autoFocus}
        aria-invalid={invalid || undefined}
        onKeyDown={(e) => {
          if (e.key === "Enter" && onSubmit) {
            e.preventDefault();
            onSubmit();
          }
        }}
      >
        <InputOTPGroup aria-invalid={invalid || undefined}>
          {Array.from({ length: PIN_LENGTH }, (_, index) => (
            <InputOTPSlot
              key={index}
              index={index}
              masked={masked}
              aria-invalid={invalid || undefined}
              className="size-11 text-base font-medium tabular-nums"
            />
          ))}
        </InputOTPGroup>
      </InputOTP>
      <Button
        type="button"
        variant="ghost"
        size="icon-sm"
        disabled={disabled}
        aria-label={masked ? "Hiện mã PIN" : "Ẩn mã PIN"}
        onClick={() => setMasked((prev) => !prev)}
      >
        {masked ? (
          <Eye className="size-4" aria-hidden="true" />
        ) : (
          <EyeOff className="size-4" aria-hidden="true" />
        )}
      </Button>
    </div>
  );
}

import { useEffect, useRef, useState, type FormEvent } from "react";
import { Loader2, Plus, Trash2 } from "lucide-react";
import { formatIpcError, getIpcClient } from "@/shared/api/ipc";
import {
  MAX_POLL_OPTIONS,
  MIN_POLL_OPTIONS,
  formatPollErrorMessage,
  validateCreatePollDraft,
} from "@/shared/domain/polls";
import { Button } from "@/shared/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/shared/ui/dialog";
import { Input } from "@/shared/ui/input";
import { Label } from "@/shared/ui/label";
import { ScrollArea } from "@/shared/ui/scroll-area";
import { Switch } from "@/shared/ui/switch";

interface CreatePollDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  groupId: string;
  groupName: string;
}

interface OptionDraft {
  id: number;
  value: string;
}

const EXPIRY_PRESETS = [
  { label: "Không giới hạn", hours: 0 },
  { label: "1 giờ", hours: 1 },
  { label: "24 giờ", hours: 24 },
  { label: "3 ngày", hours: 72 },
  { label: "7 ngày", hours: 168 },
] as const;

function makeInitialOptions(nextIdRef: { current: number }): OptionDraft[] {
  const first = nextIdRef.current++;
  const second = nextIdRef.current++;
  return [
    { id: first, value: "" },
    { id: second, value: "" },
  ];
}

export function CreatePollDialog({
  open,
  onOpenChange,
  groupId,
  groupName,
}: CreatePollDialogProps) {
  const nextOptionIdRef = useRef(1);
  const submitSessionRef = useRef(0);
  const [question, setQuestion] = useState("");
  const [options, setOptions] = useState<OptionDraft[]>(() => [
    { id: 1, value: "" },
    { id: 2, value: "" },
  ]);
  const [allowMultiChoices, setAllowMultiChoices] = useState(true);
  const [allowAddNewOption, setAllowAddNewOption] = useState(true);
  const [isAnonymous, setIsAnonymous] = useState(false);
  const [isHideVotePreview, setIsHideVotePreview] = useState(false);
  const [pinToBoard, setPinToBoard] = useState(false);
  const [expiryHours, setExpiryHours] = useState<number>(0);
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    submitSessionRef.current += 1;
    if (!open) {
      nextOptionIdRef.current = 1;
      setQuestion("");
      setOptions(makeInitialOptions(nextOptionIdRef));
      setAllowMultiChoices(true);
      setAllowAddNewOption(true);
      setIsAnonymous(false);
      setIsHideVotePreview(false);
      setPinToBoard(false);
      setExpiryHours(0);
      setSubmitting(false);
      setError(null);
    }
  }, [open, groupId]);

  const handleDialogOpenChange = (nextOpen: boolean) => {
    if (!nextOpen && submitting) return;
    onOpenChange(nextOpen);
  };

  const handleOptionChange = (id: number, value: string) => {
    setOptions((prev) => prev.map((item) => (item.id === id ? { ...item, value } : item)));
    if (error) setError(null);
  };

  const handleAddOptionRow = () => {
    if (options.length >= MAX_POLL_OPTIONS) return;
    const id = nextOptionIdRef.current++;
    setOptions((prev) => [...prev, { id, value: "" }]);
  };

  const handleRemoveOptionRow = (id: number) => {
    if (options.length <= MIN_POLL_OPTIONS) return;
    setOptions((prev) => prev.filter((item) => item.id !== id));
    if (error) setError(null);
  };

  const handleSubmit = async (e: FormEvent<HTMLFormElement>) => {
    e.preventDefault();
    if (submitting) return;

    const optionValues = options.map((opt) => opt.value);
    const validationError = validateCreatePollDraft(question, optionValues);
    if (validationError) {
      setError(validationError);
      return;
    }

    const cleanOptions = optionValues.map((opt) => opt.trim()).filter(Boolean);
    const expiredTime = expiryHours > 0 ? Date.now() + expiryHours * 3_600_000 : 0;
    const session = submitSessionRef.current;

    setSubmitting(true);
    setError(null);
    try {
      await getIpcClient().createPoll({
        group_id: groupId,
        question: question.trim(),
        options: cleanOptions,
        allow_multi_choices: allowMultiChoices,
        allow_add_new_option: allowAddNewOption,
        is_anonymous: isAnonymous,
        is_hide_vote_preview: isHideVotePreview,
        expired_time: expiredTime,
        pin_to_board: pinToBoard,
      });
      if (submitSessionRef.current === session) {
        onOpenChange(false);
      }
    } catch (err) {
      if (submitSessionRef.current === session) {
        setError(formatPollErrorMessage(formatIpcError(err)));
      }
    } finally {
      if (submitSessionRef.current === session) {
        setSubmitting(false);
      }
    }
  };

  return (
    <Dialog open={open} onOpenChange={handleDialogOpenChange}>
      <DialogContent className="max-w-[min(calc(100%-2rem),28rem)]">
        <DialogHeader>
          <DialogTitle>Tạo bình chọn</DialogTitle>
          <DialogDescription>Gửi bình chọn mới tới nhóm {groupName || groupId}.</DialogDescription>
        </DialogHeader>

        <form onSubmit={(e) => void handleSubmit(e)} className="flex flex-col gap-4">
          <div className="flex flex-col gap-1.5">
            <Label htmlFor="poll-question-input">Câu hỏi bình chọn</Label>
            <Input
              id="poll-question-input"
              value={question}
              onChange={(e) => {
                setQuestion(e.target.value);
                if (error) setError(null);
              }}
              placeholder="Đặt câu hỏi bình chọn..."
              disabled={submitting}
              autoFocus
            />
          </div>

          <div className="flex flex-col gap-2">
            <div className="flex items-center justify-between">
              <span className="text-sm font-medium text-foreground">Các phương án</span>
              <span className="text-xs text-muted-foreground tabular-nums">
                {options.length}/{MAX_POLL_OPTIONS}
              </span>
            </div>

            <ScrollArea className="max-h-48 pr-2">
              <div className="flex flex-col gap-2 py-0.5">
                {options.map((opt, idx) => (
                  <div key={opt.id} className="flex items-center gap-1.5">
                    <Input
                      aria-label={`Phương án ${idx + 1}`}
                      value={opt.value}
                      onChange={(e) => handleOptionChange(opt.id, e.target.value)}
                      placeholder={`Phương án ${idx + 1}`}
                      disabled={submitting}
                    />
                    {options.length > MIN_POLL_OPTIONS ? (
                      <Button
                        type="button"
                        variant="ghost"
                        size="icon-sm"
                        aria-label={`Xóa phương án ${idx + 1}`}
                        disabled={submitting}
                        onClick={() => handleRemoveOptionRow(opt.id)}
                      >
                        <Trash2 className="size-3.5 text-muted-foreground" aria-hidden="true" />
                      </Button>
                    ) : null}
                  </div>
                ))}
              </div>
            </ScrollArea>

            {options.length < MAX_POLL_OPTIONS ? (
              <Button
                type="button"
                variant="outline"
                size="sm"
                className="w-fit"
                disabled={submitting}
                onClick={handleAddOptionRow}
              >
                <Plus className="size-3.5" aria-hidden="true" />
                Thêm phương án
              </Button>
            ) : null}
          </div>

          <div className="flex flex-col gap-1.5">
            <span className="text-sm font-medium text-foreground">Thời hạn bình chọn</span>
            <div className="flex flex-wrap gap-1.5">
              {EXPIRY_PRESETS.map((preset) => {
                const active = expiryHours === preset.hours;
                return (
                  <Button
                    key={preset.hours}
                    type="button"
                    size="xs"
                    variant={active ? "default" : "outline"}
                    aria-pressed={active}
                    disabled={submitting}
                    onClick={() => setExpiryHours(preset.hours)}
                  >
                    {preset.label}
                  </Button>
                );
              })}
            </div>
          </div>

          <div className="flex flex-col gap-2.5 border-t border-border pt-3">
            <div className="flex items-center justify-between gap-3">
              <Label htmlFor="poll-multi-switch" className="font-normal">
                Chọn nhiều phương án
              </Label>
              <Switch
                id="poll-multi-switch"
                checked={allowMultiChoices}
                onCheckedChange={setAllowMultiChoices}
                disabled={submitting}
              />
            </div>

            <div className="flex items-center justify-between gap-3">
              <Label htmlFor="poll-add-option-switch" className="font-normal">
                Cho phép thêm phương án
              </Label>
              <Switch
                id="poll-add-option-switch"
                checked={allowAddNewOption}
                onCheckedChange={setAllowAddNewOption}
                disabled={submitting}
              />
            </div>

            <div className="flex items-center justify-between gap-3">
              <Label htmlFor="poll-anonymous-switch" className="font-normal">
                Bình chọn ẩn danh
              </Label>
              <Switch
                id="poll-anonymous-switch"
                checked={isAnonymous}
                onCheckedChange={setIsAnonymous}
                disabled={submitting}
              />
            </div>

            <div className="flex items-center justify-between gap-3">
              <Label htmlFor="poll-hide-preview-switch" className="font-normal">
                Ẩn kết quả trước khi bình chọn
              </Label>
              <Switch
                id="poll-hide-preview-switch"
                checked={isHideVotePreview}
                onCheckedChange={setIsHideVotePreview}
                disabled={submitting}
              />
            </div>

            <div className="flex items-center justify-between gap-3">
              <Label htmlFor="poll-pin-switch" className="font-normal">
                Ghim lên bảng tin nhóm
              </Label>
              <Switch
                id="poll-pin-switch"
                checked={pinToBoard}
                onCheckedChange={setPinToBoard}
                disabled={submitting}
              />
            </div>
          </div>

          {error ? (
            <p role="alert" className="text-xs text-destructive">
              {error}
            </p>
          ) : null}

          <DialogFooter>
            <Button
              type="button"
              variant="outline"
              disabled={submitting}
              onClick={() => handleDialogOpenChange(false)}
            >
              Hủy
            </Button>
            <Button type="submit" disabled={submitting}>
              {submitting ? <Loader2 className="size-3.5 animate-spin" aria-hidden="true" /> : null}
              Tạo bình chọn
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}

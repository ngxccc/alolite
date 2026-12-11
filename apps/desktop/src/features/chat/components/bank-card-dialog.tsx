import { useEffect, useMemo, useState, type FormEvent } from "react";
import {
  ArrowLeft,
  Check,
  ChevronDown,
  Landmark,
  Loader2,
  Plus,
  Search,
  Send,
  Trash2,
} from "lucide-react";

import { formatIpcError, getIpcClient } from "@/shared/api/ipc";
import type { BankCardPayload } from "@/shared/types/ipc.generated";
import { Badge } from "@/shared/ui/badge";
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
import { useUIStore } from "@/stores";

interface BankCatalogEntry {
  shortName: string;
  fullName: string;
  bin: string;
}

interface BankPickerFieldProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  query: string;
  onQueryChange: (query: string) => void;
  selectedBank: BankCatalogEntry | null;
  onSelectBank: (bank: BankCatalogEntry) => void;
}

export function BankPickerField({
  open,
  onOpenChange,
  query,
  onQueryChange,
  selectedBank,
  onSelectBank,
}: BankPickerFieldProps) {
  const filteredBanks = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return VIETNAM_BANKS;
    return VIETNAM_BANKS.filter(
      (b) =>
        b.shortName.toLowerCase().includes(q) ||
        b.fullName.toLowerCase().includes(q) ||
        b.bin.includes(q),
    );
  }, [query]);

  const inputValue = open
    ? query
    : selectedBank
      ? `${selectedBank.shortName} (${selectedBank.bin})`
      : query;

  return (
    <div
      className="space-y-1.5"
      onBlur={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget)) {
          onOpenChange(false);
        }
      }}
    >
      <Label htmlFor="bank-search">Ngân hàng</Label>
      <div className="relative">
        <Search
          className="pointer-events-none absolute top-2.5 left-2.5 h-4 w-4 text-muted-foreground"
          aria-hidden="true"
        />
        <Input
          id="bank-search"
          role="combobox"
          aria-expanded={open}
          aria-autocomplete="list"
          value={inputValue}
          onFocus={() => onOpenChange(true)}
          onClick={() => onOpenChange(true)}
          onChange={(e) => {
            onQueryChange(e.target.value);
            if (!open) onOpenChange(true);
          }}
          onKeyDown={(e) => {
            if (e.key === "Escape") {
              onOpenChange(false);
              return;
            }
            if (e.key === "Enter") {
              e.preventDefault();
              if (filteredBanks.length > 0) {
                onSelectBank(filteredBanks[0]!);
                onOpenChange(false);
              }
            }
          }}
          placeholder="Tìm theo tên hoặc mã BIN (VD: MB Bank, Vietcombank)"
          className="pr-8 pl-8"
        />
        <Button
          type="button"
          variant="ghost"
          size="icon-xs"
          aria-label={open ? "Thu gọn danh sách ngân hàng" : "Mở danh sách ngân hàng"}
          onClick={() => onOpenChange(!open)}
          className="absolute top-1.5 right-1.5 h-6 w-6 text-muted-foreground"
        >
          <ChevronDown
            className={`h-3.5 w-3.5 transition-transform ${open ? "rotate-180" : ""}`}
            aria-hidden="true"
          />
        </Button>
      </div>
      {open ? (
        <ScrollArea className="h-36 rounded-md border border-border">
          <div className="divide-y divide-border/60 p-1">
            {filteredBanks.map((bank) => {
              const active = selectedBank?.bin === bank.bin;
              return (
                <Button
                  key={bank.bin}
                  type="button"
                  variant={active ? "secondary" : "ghost"}
                  aria-pressed={active}
                  onMouseDown={(e) => {
                    e.preventDefault();
                  }}
                  onClick={() => {
                    onSelectBank(bank);
                    onOpenChange(false);
                  }}
                  className="h-auto w-full justify-between px-2.5 py-2 text-left font-normal"
                >
                  <div className="min-w-0 flex-1">
                    <p className="truncate text-sm font-medium">{bank.shortName}</p>
                    <p className="truncate text-[11px] text-muted-foreground">{bank.fullName}</p>
                  </div>
                  {active ? (
                    <Check className="h-4 w-4 shrink-0 text-primary" aria-hidden="true" />
                  ) : null}
                </Button>
              );
            })}
            {filteredBanks.length === 0 ? (
              <p className="px-2 py-4 text-center text-xs text-muted-foreground">
                Không tìm thấy ngân hàng phù hợp
              </p>
            ) : null}
          </div>
        </ScrollArea>
      ) : null}
    </div>
  );
}

const VIETNAM_BANKS: readonly BankCatalogEntry[] = [
  { shortName: "ABBank", fullName: "Ngân hàng TMCP An Bình", bin: "970425" },
  { shortName: "ACB", fullName: "Ngân hàng TMCP Á Châu", bin: "970416" },
  {
    shortName: "Agribank",
    fullName: "Ngân hàng Nông nghiệp và Phát triển Nông thôn",
    bin: "970405",
  },
  { shortName: "BIDV", fullName: "Ngân hàng TMCP Đầu tư và Phát triển Việt Nam", bin: "970418" },
  { shortName: "Cake by VPBank", fullName: "Ngân hàng số Cake by VPBank", bin: "546034" },
  { shortName: "Eximbank", fullName: "Ngân hàng TMCP Xuất Nhập khẩu Việt Nam", bin: "970431" },
  { shortName: "HDBank", fullName: "Ngân hàng TMCP Phát triển TP.HCM", bin: "970437" },
  { shortName: "LPBank", fullName: "Ngân hàng TMCP Lộc Phát Việt Nam", bin: "970449" },
  { shortName: "MB Bank", fullName: "Ngân hàng TMCP Quân đội", bin: "970422" },
  { shortName: "MSB", fullName: "Ngân hàng TMCP Hàng Hải Việt Nam", bin: "970426" },
  { shortName: "Nam A Bank", fullName: "Ngân hàng TMCP Nam Á", bin: "970428" },
  { shortName: "OCB", fullName: "Ngân hàng TMCP Phương Đông", bin: "970448" },
  { shortName: "Sacombank", fullName: "Ngân hàng TMCP Sài Gòn Thương Tín", bin: "970403" },
  { shortName: "SeABank", fullName: "Ngân hàng TMCP Đông Nam Á", bin: "970440" },
  { shortName: "SHB", fullName: "Ngân hàng TMCP Sài Gòn - Hà Nội", bin: "970443" },
  { shortName: "Techcombank", fullName: "Ngân hàng TMCP Kỹ thương Việt Nam", bin: "970407" },
  { shortName: "Timo", fullName: "Ngân hàng số Timo by BVBank", bin: "963388" },
  { shortName: "TPBank", fullName: "Ngân hàng TMCP Tiên Phong", bin: "970423" },
  { shortName: "VIB", fullName: "Ngân hàng TMCP Quốc tế Việt Nam", bin: "970441" },
  { shortName: "Vietcombank", fullName: "Ngân hàng TMCP Ngoại thương Việt Nam", bin: "970436" },
  { shortName: "VietinBank", fullName: "Ngân hàng TMCP Công thương Việt Nam", bin: "970415" },
  { shortName: "VPBank", fullName: "Ngân hàng TMCP Việt Nam Thịnh Vượng", bin: "970432" },
];

const STORAGE_KEY = "alolite.saved_bank_cards.v1";

const BANK_ACCOUNT_RE = /^[A-Za-z0-9]{4,32}$/;

function loadSavedCards(): BankCardPayload[] {
  try {
    const raw = window.localStorage.getItem(STORAGE_KEY);
    if (!raw) return [];
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    const normalized: BankCardPayload[] = [];
    for (let i = 0; i < parsed.length; i += 1) {
      const item: unknown = parsed[i];
      if (!item || typeof item !== "object") continue;
      const rec = item as Partial<BankCardPayload>;
      const bankName = typeof rec.bank_name === "string" ? rec.bank_name.trim() : "";
      const bankNumber = typeof rec.bank_number === "string" ? rec.bank_number.trim() : "";
      if (!bankName || !BANK_ACCOUNT_RE.test(bankNumber)) continue;
      const id =
        typeof rec.id === "string" && rec.id.trim()
          ? rec.id.trim()
          : `bank-saved-${i}-${bankNumber}`;
      normalized.push({
        account_id:
          typeof rec.account_id === "string" && rec.account_id.trim() ? rec.account_id.trim() : id,
        id,
        bank_logo: typeof rec.bank_logo === "string" ? rec.bank_logo : null,
        bank_name: bankName,
        bank_number: bankNumber,
        bin: typeof rec.bin === "string" ? rec.bin.trim() : "",
        holder_name: typeof rec.holder_name === "string" ? rec.holder_name.trim() : "",
        is_default: Boolean(rec.is_default),
        is_public: rec.is_public !== false,
      });
    }
    return normalized;
  } catch {
    return [];
  }
}

function saveCards(cards: readonly BankCardPayload[]) {
  try {
    window.localStorage.setItem(STORAGE_KEY, JSON.stringify(cards));
  } catch {
    // Ignore storage quota errors in restricted webview contexts.
  }
}

interface BankCardDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  threadId: string;
  isGroup: boolean;
  threadName: string;
}

export function BankCardDialog({
  open,
  onOpenChange,
  threadId,
  isGroup,
  threadName,
}: BankCardDialogProps) {
  const showToast = useUIStore((s) => s.showToast);
  const [cards, setCards] = useState<BankCardPayload[]>(() => loadSavedCards());
  const [view, setView] = useState<"list" | "add">("list");
  const [bankQuery, setBankQuery] = useState("");
  const [bankDropdownOpen, setBankDropdownOpen] = useState(false);
  const [selectedBank, setSelectedBank] = useState<BankCatalogEntry | null>(null);
  const [bankNumber, setBankNumber] = useState("");
  const [holderName, setHolderName] = useState("");
  const [sendingId, setSendingId] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!open) {
      setView("list");
      setBankQuery("");
      setBankDropdownOpen(false);
      setSelectedBank(null);
      setBankNumber("");
      setHolderName("");
      setSendingId(null);
      setError(null);
    } else {
      setCards(loadSavedCards());
    }
  }, [open]);

  const updateSavedCards = (next: BankCardPayload[]) => {
    setCards(next);
    saveCards(next);
  };

  const handleSendCard = async (card: BankCardPayload) => {
    if (sendingId) return;
    setSendingId(card.id);
    setError(null);
    try {
      await getIpcClient().sendBankCard(threadId, isGroup, card);
      showToast(`Đã gửi thẻ ${card.bank_name}`);
      onOpenChange(false);
    } catch (err) {
      setError(formatIpcError(err));
    } finally {
      setSendingId(null);
    }
  };

  const handleSetDefault = (id: string) => {
    updateSavedCards(cards.map((c) => ({ ...c, is_default: c.id === id })));
  };

  const handleDeleteCard = (id: string) => {
    const remaining = cards.filter((c) => c.id !== id);
    if (remaining.length > 0 && !remaining.some((c) => c.is_default)) {
      remaining[0] = { ...remaining[0]!, is_default: true };
    }
    updateSavedCards(remaining);
  };

  const buildDraftCard = (): BankCardPayload | null => {
    if (!selectedBank) {
      setError("Vui lòng chọn ngân hàng");
      return null;
    }
    const cleanNum = bankNumber.trim().replace(/\s+/g, "");
    if (!BANK_ACCOUNT_RE.test(cleanNum)) {
      setError("Số tài khoản chỉ gồm 4–32 chữ cái hoặc chữ số");
      return null;
    }
    const cleanHolder = holderName.trim().toUpperCase();
    const id = `bank-${crypto.randomUUID()}`;
    return {
      account_id: id,
      id,
      bank_logo: null,
      bank_name: selectedBank.shortName,
      bank_number: cleanNum,
      bin: selectedBank.bin,
      holder_name: cleanHolder,
      is_default: cards.length === 0,
      is_public: true,
    };
  };

  const handleSaveCard = (e: FormEvent, sendImmediately: boolean) => {
    e.preventDefault();
    const created = buildDraftCard();
    if (!created) return;
    const next = [...cards, created];
    updateSavedCards(next);
    setSelectedBank(null);
    setBankQuery("");
    setBankDropdownOpen(false);
    setBankNumber("");
    setHolderName("");
    setError(null);
    setView("list");
    if (sendImmediately) {
      void handleSendCard(created);
    }
  };

  return (
    <Dialog
      open={open}
      onOpenChange={(nextOpen) => {
        if (!nextOpen && sendingId) return;
        onOpenChange(nextOpen);
      }}
    >
      <DialogContent className="sm:max-w-md">
        <DialogHeader>
          <div className="flex items-center gap-2">
            {view === "add" ? (
              <Button
                type="button"
                variant="ghost"
                size="icon-xs"
                aria-label="Quay lại danh sách tài khoản"
                disabled={Boolean(sendingId)}
                onClick={() => {
                  setView("list");
                  setBankDropdownOpen(false);
                  setError(null);
                }}
              >
                <ArrowLeft className="h-4 w-4" aria-hidden="true" />
              </Button>
            ) : null}
            <DialogTitle>
              {view === "list" ? "Gửi nhanh tài khoản ngân hàng" : "Thêm tài khoản ngân hàng"}
            </DialogTitle>
          </div>
          <DialogDescription>
            {view === "list"
              ? `Chọn tài khoản để gửi thẻ chuyển khoản tới ${threadName}.`
              : "Thông tin tài khoản được lưu trên thiết bị này để gửi nhanh kèm mã VietQR."}
          </DialogDescription>
        </DialogHeader>

        {error ? (
          <p
            role="alert"
            className="rounded-md bg-destructive/10 px-3 py-2 text-xs text-destructive"
          >
            {error}
          </p>
        ) : null}

        {view === "list" ? (
          <div className="space-y-3">
            {cards.length === 0 ? (
              <div className="flex flex-col items-center gap-2 rounded-lg border border-dashed border-border py-8 text-center">
                <Landmark className="h-7 w-7 text-muted-foreground" aria-hidden="true" />
                <p className="text-sm font-medium">Chưa có tài khoản ngân hàng nào</p>
                <p className="max-w-xs text-xs text-muted-foreground">
                  Thêm tài khoản để gửi thẻ ngân hàng kèm mã VietQR chỉ với một lần bấm.
                </p>
              </div>
            ) : (
              <ScrollArea className="max-h-64 pr-2">
                <div className="space-y-2">
                  {cards.map((card) => {
                    const isSending = sendingId === card.id;
                    return (
                      <div
                        key={card.id}
                        className="flex items-center justify-between gap-2 rounded-lg border border-border bg-card p-2.5"
                      >
                        <div className="flex min-w-0 flex-1 items-center gap-2.5">
                          <div className="flex h-8 w-8 shrink-0 items-center justify-center rounded-md border border-border bg-muted text-muted-foreground">
                            <Landmark className="h-4 w-4" aria-hidden="true" />
                          </div>
                          <div className="min-w-0 flex-1">
                            <div className="flex items-center gap-1.5">
                              <p className="truncate text-sm font-medium">{card.bank_name}</p>
                              {card.is_default ? (
                                <Badge variant="secondary" className="h-4 px-1.5 text-[10px]">
                                  Mặc định
                                </Badge>
                              ) : null}
                            </div>
                            <p className="truncate text-xs text-muted-foreground tabular-nums">
                              {card.bank_number}
                              {card.holder_name ? ` · ${card.holder_name}` : ""}
                            </p>
                          </div>
                        </div>
                        <div className="flex shrink-0 items-center gap-1">
                          {!card.is_default ? (
                            <Button
                              type="button"
                              variant="ghost"
                              size="icon-xs"
                              aria-label={`Đặt ${card.bank_name} làm mặc định`}
                              title="Đặt làm mặc định"
                              disabled={Boolean(sendingId)}
                              onClick={() => handleSetDefault(card.id)}
                            >
                              <Check className="h-3.5 w-3.5" aria-hidden="true" />
                            </Button>
                          ) : null}
                          <Button
                            type="button"
                            variant="ghost"
                            size="icon-xs"
                            aria-label={`Xóa tài khoản ${card.bank_name}`}
                            onClick={() => handleDeleteCard(card.id)}
                            disabled={Boolean(sendingId)}
                          >
                            <Trash2
                              className="h-3.5 w-3.5 text-muted-foreground"
                              aria-hidden="true"
                            />
                          </Button>
                          <Button
                            type="button"
                            variant="default"
                            size="xs"
                            onClick={() => void handleSendCard(card)}
                            disabled={Boolean(sendingId)}
                          >
                            {isSending ? (
                              <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
                            ) : (
                              <Send className="h-3 w-3" aria-hidden="true" />
                            )}
                            <span>Gửi</span>
                          </Button>
                        </div>
                      </div>
                    );
                  })}
                </div>
              </ScrollArea>
            )}

            <DialogFooter>
              <Button
                type="button"
                variant="outline"
                onClick={() => onOpenChange(false)}
                disabled={Boolean(sendingId)}
              >
                Đóng
              </Button>
              <Button
                type="button"
                variant="default"
                onClick={() => {
                  setView("add");
                  setError(null);
                }}
                disabled={Boolean(sendingId)}
              >
                <Plus className="h-4 w-4" aria-hidden="true" />
                <span>Thêm tài khoản ngân hàng</span>
              </Button>
            </DialogFooter>
          </div>
        ) : (
          <form onSubmit={(e) => handleSaveCard(e, true)} className="space-y-3">
            <BankPickerField
              open={bankDropdownOpen}
              onOpenChange={setBankDropdownOpen}
              query={bankQuery}
              onQueryChange={setBankQuery}
              selectedBank={selectedBank}
              onSelectBank={(bank) => {
                setSelectedBank(bank);
                setBankQuery("");
                setBankDropdownOpen(false);
                setError(null);
              }}
            />

            <div className="space-y-1.5">
              <Label htmlFor="bank-account-number">Số tài khoản</Label>
              <Input
                id="bank-account-number"
                value={bankNumber}
                onChange={(e) => {
                  setBankNumber(e.target.value);
                  if (error) setError(null);
                }}
                placeholder="Nhập số tài khoản"
                className="tabular-nums"
                autoComplete="off"
              />
            </div>

            <div className="space-y-1.5">
              <Label htmlFor="bank-holder-name">Tên chủ tài khoản</Label>
              <Input
                id="bank-holder-name"
                value={holderName}
                onChange={(e) => setHolderName(e.target.value)}
                placeholder="VD: NGUYEN VAN A (không bắt buộc)"
                autoComplete="off"
              />
            </div>

            <DialogFooter>
              <Button
                type="button"
                variant="outline"
                onClick={(e) => handleSaveCard(e, false)}
                disabled={Boolean(sendingId)}
              >
                Chỉ lưu
              </Button>
              <Button type="submit" disabled={Boolean(sendingId)}>
                {sendingId ? (
                  <Loader2 className="h-4 w-4 animate-spin" aria-hidden="true" />
                ) : (
                  <Send className="h-3.5 w-3.5" aria-hidden="true" />
                )}
                <span>Lưu và gửi</span>
              </Button>
            </DialogFooter>
          </form>
        )}
      </DialogContent>
    </Dialog>
  );
}

import type { BankCardPayload } from "@/shared/types/ipc.generated";

export const LEGACY_SAVED_BANK_CARDS_KEY = "alolite.saved_bank_cards.v1";
export const SAVED_BANK_CARDS_KEY_PREFIX = "alolite.saved_bank_cards.v2.";
export const BANK_ACCOUNT_RE = /^[A-Za-z0-9]{4,32}$/;

function getStorage(): Storage | null {
  if (typeof localStorage === "undefined") return null;
  try {
    return localStorage;
  } catch {
    return null;
  }
}

export function savedBankCardsKey(uin: string | null | undefined): string | null {
  const cleanUin = typeof uin === "string" ? uin.trim() : "";
  if (!cleanUin) return null;
  return `${SAVED_BANK_CARDS_KEY_PREFIX}${cleanUin}`;
}

export function removeLegacySavedBankCards(): void {
  const storage = getStorage();
  if (!storage) return;
  try {
    storage.removeItem(LEGACY_SAVED_BANK_CARDS_KEY);
  } catch {
    // Ignore storage access errors in restricted webview contexts.
  }
}

export function loadSavedBankCards(uin: string | null | undefined): BankCardPayload[] {
  removeLegacySavedBankCards();
  const key = savedBankCardsKey(uin);
  if (!key) return [];
  const storage = getStorage();
  if (!storage) return [];
  try {
    const raw = storage.getItem(key);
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

export function saveSavedBankCards(
  uin: string | null | undefined,
  cards: readonly BankCardPayload[],
): void {
  removeLegacySavedBankCards();
  const key = savedBankCardsKey(uin);
  if (!key) return;
  const storage = getStorage();
  if (!storage) return;
  try {
    storage.setItem(key, JSON.stringify(cards));
  } catch {
    // Ignore storage quota errors in restricted webview contexts.
  }
}

/**
 * Clears saved bank cards from localStorage.
 * Always removes the legacy unscoped v1 key. When `uin` is provided, removes only that account's
 * v2 key; when omitted, removes all `alolite.saved_bank_cards.v2.*` entries.
 */
export function clearSavedBankCards(uin?: string | null): void {
  const storage = getStorage();
  if (!storage) return;
  try {
    storage.removeItem(LEGACY_SAVED_BANK_CARDS_KEY);
    const scopedKey = savedBankCardsKey(uin);
    if (scopedKey) {
      storage.removeItem(scopedKey);
      return;
    }
    const keysToRemove: string[] = [];
    for (let i = 0; i < storage.length; i += 1) {
      const k = storage.key(i);
      if (k && k.startsWith(SAVED_BANK_CARDS_KEY_PREFIX)) {
        keysToRemove.push(k);
      }
    }
    for (const k of keysToRemove) {
      storage.removeItem(k);
    }
  } catch {
    // Ignore storage access errors in restricted webview contexts.
  }
}

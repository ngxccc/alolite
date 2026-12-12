import { LEGACY_SAVED_BANK_CARDS_KEY } from "./saved-bank-cards.constants";
import { afterEach, beforeEach, describe, expect, it } from "bun:test";
import type { BankCardPayload } from "@/shared/types/ipc.generated";
import {
  clearSavedBankCards,
  loadSavedBankCards,
  savedBankCardsKey,
  saveSavedBankCards,
} from "./saved-bank-cards";

function makeCard(overrides: Partial<BankCardPayload> = {}): BankCardPayload {
  return {
    account_id: "card-1",
    id: "card-1",
    bank_logo: null,
    bank_name: "MB Bank",
    bank_number: "0123456789",
    bin: "970422",
    holder_name: "NGUYEN VAN A",
    is_default: true,
    is_public: true,
    ...overrides,
  };
}

function createMemoryStorage(): Storage {
  const store = new Map<string, string>();
  return {
    get length() {
      return store.size;
    },
    clear() {
      store.clear();
    },
    getItem(key: string) {
      return store.has(key) ? store.get(key)! : null;
    },
    key(index: number) {
      return Array.from(store.keys())[index] ?? null;
    },
    removeItem(key: string) {
      store.delete(key);
    },
    setItem(key: string, value: string) {
      store.set(key, String(value));
    },
  };
}

describe("saved-bank-cards storage (M-18)", () => {
  const originalLocalStorage = globalThis.localStorage;

  beforeEach(() => {
    Object.defineProperty(globalThis, "localStorage", {
      value: createMemoryStorage(),
      configurable: true,
      writable: true,
    });
  });

  afterEach(() => {
    Object.defineProperty(globalThis, "localStorage", {
      value: originalLocalStorage,
      configurable: true,
      writable: true,
    });
  });

  it("scopes keys strictly by account uin and refuses empty uin", () => {
    expect(savedBankCardsKey("1001")).toBe("alolite.saved_bank_cards.v2.1001");
    expect(savedBankCardsKey(" 2002 ")).toBe("alolite.saved_bank_cards.v2.2002");
    expect(savedBankCardsKey("")).toBeNull();
    expect(savedBankCardsKey("   ")).toBeNull();
    expect(savedBankCardsKey(null)).toBeNull();
    expect(savedBankCardsKey(undefined)).toBeNull();
  });

  it("isolates saved bank cards per account and never shares across uins", () => {
    const cardA = makeCard({ id: "a1", bank_number: "1111222233" });
    const cardB = makeCard({ id: "b1", bank_name: "Vietcombank", bank_number: "9999888877" });

    saveSavedBankCards("1001", [cardA]);
    saveSavedBankCards("2002", [cardB]);
    saveSavedBankCards("", [makeCard({ id: "anon" })]);

    expect(loadSavedBankCards("1001")).toEqual([cardA]);
    expect(loadSavedBankCards("2002")).toEqual([cardB]);
    expect(loadSavedBankCards("3003")).toEqual([]);
    expect(loadSavedBankCards("")).toEqual([]);
  });

  it("removes legacy global v1 entry on load, save, and clear", () => {
    localStorage.setItem(LEGACY_SAVED_BANK_CARDS_KEY, JSON.stringify([makeCard()]));
    expect(loadSavedBankCards("1001")).toEqual([]);
    expect(localStorage.getItem(LEGACY_SAVED_BANK_CARDS_KEY)).toBeNull();

    localStorage.setItem(LEGACY_SAVED_BANK_CARDS_KEY, JSON.stringify([makeCard()]));
    saveSavedBankCards("1001", [makeCard()]);
    expect(localStorage.getItem(LEGACY_SAVED_BANK_CARDS_KEY)).toBeNull();
  });

  it("clears specific account or all accounts and legacy key", () => {
    localStorage.setItem(LEGACY_SAVED_BANK_CARDS_KEY, JSON.stringify([makeCard()]));
    saveSavedBankCards("1001", [makeCard({ id: "a1" })]);
    saveSavedBankCards("2002", [makeCard({ id: "b1" })]);
    localStorage.setItem("unrelated.key", "keep");

    clearSavedBankCards("1001");
    expect(loadSavedBankCards("1001")).toEqual([]);
    expect(loadSavedBankCards("2002")).toHaveLength(1);
    expect(localStorage.getItem("unrelated.key")).toBe("keep");

    localStorage.setItem(LEGACY_SAVED_BANK_CARDS_KEY, "legacy");
    clearSavedBankCards();
    expect(localStorage.getItem(LEGACY_SAVED_BANK_CARDS_KEY)).toBeNull();
    expect(loadSavedBankCards("2002")).toEqual([]);
    expect(localStorage.getItem("unrelated.key")).toBe("keep");
  });
});

import type {
  AccountPrivacyPatch,
  AccountPrivacySettings,
  AppSettings,
  TwoFactorUpdateOutcome,
} from "@/shared/types/ipc.generated";
import { getIpcClient } from "@/shared/api/ipc";

export function requestQr(): Promise<void> {
  return getIpcClient().requestQr();
}

export function loginPassword(
  phone: string,
  pass: string,
  captchaToken?: string,
  captchaAnswer?: string,
): Promise<void> {
  return getIpcClient().loginPassword(phone, pass, captchaToken, captchaAnswer);
}

export function refreshCaptcha(): Promise<void> {
  return getIpcClient().refreshCaptcha();
}

export function logout(): Promise<void> {
  return getIpcClient().logout();
}

export function switchAccount(uin: string): Promise<void> {
  return getIpcClient().switchAccount(uin);
}

export function addNewAccount(): Promise<void> {
  return getIpcClient().addNewAccount();
}

export function wipeLocalData(): Promise<void> {
  return getIpcClient().wipeLocalData();
}

export function resetAppData(): Promise<void> {
  return getIpcClient().resetAppData();
}

export function fetchAccountSettings(): Promise<AccountPrivacySettings> {
  return getIpcClient().fetchAccountSettings();
}

export function updateAccountPrivacySetting(patch: AccountPrivacyPatch): Promise<AppSettings> {
  return getIpcClient().updateAccountPrivacySetting(patch);
}

export function updateTwoFactorSetting(
  enabled: boolean,
  otp?: string | null,
): Promise<TwoFactorUpdateOutcome> {
  return getIpcClient().updateTwoFactorSetting(enabled, otp);
}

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

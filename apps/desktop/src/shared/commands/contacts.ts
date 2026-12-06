import { getIpcClient } from "@/shared/api/ipc";

export function lookupPhone(phone: string): Promise<void> {
  return getIpcClient().lookupPhone(phone);
}

export function checkFriendStatus(userId: string): Promise<void> {
  const client = getIpcClient();
  if (!client.isTauriRuntime()) return Promise.resolve();
  return client.checkFriendStatus(userId);
}

export function addFriend(userId: string, userName: string): Promise<void> {
  return getIpcClient().addFriend(userId, userName);
}

export function acceptFriend(userId: string, userName: string): Promise<void> {
  return getIpcClient().acceptFriend(userId, userName);
}

export function getFriendRequests(): Promise<void> {
  return getIpcClient().getFriendRequests();
}

export function dismissRecommendation(userId: string): Promise<void> {
  return getIpcClient().dismissRecommendation(userId);
}

export function rejectFriend(userId: string, userName: string): Promise<void> {
  return getIpcClient().rejectFriend(userId, userName);
}

export function undoFriend(userId: string, userName: string): Promise<void> {
  return getIpcClient().undoFriend(userId, userName);
}

export type { UserProfileDetail } from "@/shared/api/ipc";

export function fetchUserProfile(userId: string) {
  return getIpcClient().fetchUserProfile(userId);
}

export function updateMyProfile(name: string, gender: number, dob: string, status?: string) {
  return getIpcClient().updateMyProfile(name, gender, dob, status);
}

export function blockUser(userId: string) {
  return getIpcClient().blockUser(userId);
}

export function unblockUser(userId: string) {
  return getIpcClient().unblockUser(userId);
}

export function removeFriend(userId: string) {
  return getIpcClient().removeFriend(userId);
}

export function reportUser(userId: string, reason: number, content?: string) {
  return getIpcClient().reportUser(userId, reason, content);
}

export function setContactAlias(friendId: string, alias: string): Promise<void> {
  return getIpcClient().setContactAlias(friendId, alias);
}

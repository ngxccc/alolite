import { ipc, isTauriRuntime } from "./ipc";

export type IpcClient = typeof ipc & {
  isTauriRuntime: () => boolean;
};

const defaultIpcClient: IpcClient = {
  ...ipc,
  isTauriRuntime,
};

let activeIpcClient: IpcClient = defaultIpcClient;

export function getIpcClient(): IpcClient {
  return activeIpcClient;
}

export function setIpcClient(client: IpcClient): void {
  activeIpcClient = client;
}

export function resetIpcClient(): void {
  activeIpcClient = defaultIpcClient;
}

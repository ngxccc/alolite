import type React from "react";
import { useEffect } from "react";
import {
  Cloud,
  Lock,
  MessageSquare,
  Palette,
  Phone,
  Settings,
  Sparkles,
  User,
  Wrench,
  X,
} from "lucide-react";
import { ipc, isTauriRuntime } from "@/shared/api/ipc";
import type { AppSettings } from "@/shared/types/ipc.generated";
import { Button } from "@/shared/ui/button";
import { Dialog, DialogContent, DialogTitle } from "@/shared/ui/dialog";
import { ScrollArea } from "@/shared/ui/scroll-area";
import { Tabs, TabsList, TabsTrigger } from "@/shared/ui/tabs";
import { useAuthStore, useChatStore, useUIStore, type SettingsTab } from "@/stores";
import {
  AccountTab,
  AppearanceTab,
  CallTab,
  GeneralTab,
  MessagesTab,
  PrivacyTab,
  SyncTab,
  UpdateTab,
  UtilitiesTab,
} from "./tabs";
import type { SettingsTabProps } from "./types";

const SETTINGS_TABS: {
  id: SettingsTab;
  label: string;
  icon: typeof Settings;
}[] = [
  { id: "general", label: "Cài đặt chung", icon: Settings },
  { id: "account", label: "Tài khoản", icon: User },
  { id: "privacy", label: "Quyền riêng tư", icon: Lock },
  { id: "call", label: "Cuộc gọi", icon: Phone },
  { id: "sync", label: "Đồng bộ tin nhắn", icon: Cloud },
  { id: "appearance", label: "Giao diện", icon: Palette },
  { id: "messages", label: "Tin nhắn", icon: MessageSquare },
  { id: "utilities", label: "Tiện ích", icon: Wrench },
  { id: "update", label: "Cập nhật", icon: Sparkles },
];

const TAB_COMPONENTS: Record<SettingsTab, React.ComponentType<SettingsTabProps>> = {
  general: GeneralTab,
  account: AccountTab,
  privacy: PrivacyTab,
  call: CallTab,
  sync: SyncTab,
  appearance: AppearanceTab,
  messages: MessagesTab,
  utilities: UtilitiesTab,
  update: UpdateTab,
};

export function SettingsModal() {
  const settingsOpen = useUIStore((s) => s.settingsOpen);
  const activeSettingsTab = useUIStore((s) => s.activeSettingsTab);
  const setSettingsOpen = useUIStore((s) => s.setSettingsOpen);
  const settings = useChatStore((s) => s.settings);
  const setSettings = useChatStore((s) => s.setSettings);
  const setSavedAccounts = useAuthStore((s) => s.setSavedAccounts);

  useEffect(() => {
    if (!settingsOpen || !isTauriRuntime()) return;
    if (activeSettingsTab === "account") {
      void ipc.listSavedAccounts().then((accounts) => setSavedAccounts(accounts));
    }
  }, [settingsOpen, activeSettingsTab, setSavedAccounts]);

  if (!settingsOpen || !settings) return null;

  const updateSettings = (patch: Partial<AppSettings>) => {
    const next: AppSettings = { ...settings, ...patch };
    setSettings(next);
    void ipc.saveSettings(next);
  };

  const ActiveTabContent = TAB_COMPONENTS[activeSettingsTab];

  return (
    <Dialog open={settingsOpen} onOpenChange={(open) => !open && setSettingsOpen(false)}>
      <DialogContent
        className="flex h-[min(42rem,calc(100vh-2rem))] w-[min(46rem,calc(100vw-2rem))] max-w-[min(46rem,calc(100vw-2rem))] flex-row gap-0 overflow-hidden rounded-lg p-0"
        showCloseButton={false}
      >
        <Tabs
          orientation="vertical"
          value={activeSettingsTab}
          onValueChange={(value) => setSettingsOpen(true, value as SettingsTab)}
          className="w-44 shrink-0 flex-col gap-0 overflow-y-auto bg-card px-2 py-4 sm:w-48"
        >
          <DialogTitle className="mb-2 px-2 text-lg font-medium text-foreground">
            Cài đặt
          </DialogTitle>

          <TabsList variant="line" className="w-full gap-0.5 p-0">
            {SETTINGS_TABS.map((item) => {
              const Icon = item.icon;
              return (
                <TabsTrigger
                  key={item.id}
                  value={item.id}
                  className="h-9 flex-none gap-2.5 rounded-md px-2.5 text-sm font-normal text-foreground after:hidden hover:bg-white/5 data-active:bg-accent data-active:text-foreground"
                >
                  <Icon className="h-4.5 w-4.5 shrink-0 text-muted-foreground" />
                  <span className="truncate">{item.label}</span>
                </TabsTrigger>
              );
            })}
          </TabsList>
        </Tabs>

        <div className="relative flex flex-1 flex-col overflow-hidden bg-canvas">
          <Button
            type="button"
            variant="ghost"
            size="icon-xs"
            onClick={() => setSettingsOpen(false)}
            className="absolute top-3 right-3 z-10 inline-flex h-6 w-6 cursor-pointer items-center justify-center rounded-md text-muted-foreground hover:bg-white/8 hover:text-foreground"
          >
            <X className="h-4.5 w-4.5" />
          </Button>

          <ScrollArea className="min-h-0 flex-1">
            <div className="px-6 py-4">
              <ActiveTabContent settings={settings} updateSettings={updateSettings} />
            </div>
          </ScrollArea>
        </div>
      </DialogContent>
    </Dialog>
  );
}

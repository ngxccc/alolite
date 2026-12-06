import type React from "react";
import { useEffect } from "react";
import {
  Briefcase,
  Cloud,
  Lock,
  MessageSquare,
  Palette,
  Phone,
  Settings,
  ArrowDownToLine,
  User,
  Wrench,
  X,
} from "lucide-react";
import { Button } from "@/shared/ui/button";
import { Dialog, DialogContent, DialogTitle } from "@/shared/ui/dialog";
import { ScrollArea } from "@/shared/ui/scroll-area";
import { Tabs, TabsList, TabsTrigger } from "@/shared/ui/tabs";
import { fetchBizAccount } from "@/shared/commands";
import {
  useAuthStore,
  useBusinessStore,
  useSettingsStore,
  useUIStore,
  type SettingsTab,
} from "@/stores";
import {
  AccountTab,
  AppearanceTab,
  BusinessTab,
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
  { id: "business", label: "zBusiness", icon: Briefcase },
  { id: "update", label: "Cập nhật", icon: ArrowDownToLine },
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
  business: BusinessTab,
  update: UpdateTab,
};

export function SettingsModal() {
  const settingsOpen = useUIStore((s) => s.settingsOpen);
  const activeSettingsTab = useUIStore((s) => s.activeSettingsTab);
  const setSettingsOpen = useUIStore((s) => s.setSettingsOpen);
  const settings = useSettingsStore((s) => s.settings);
  const updateSettings = useSettingsStore((s) => s.updateSettings);
  const refreshSavedAccounts = useAuthStore((s) => s.refreshSavedAccounts);
  const loggedIn = useAuthStore((s) => s.loggedIn);
  const ownUin = useAuthStore((s) => s.uin);
  const ownBizProfile = useBusinessStore((s) => s.ownBizProfile);
  const ownBizCheckedForUin = useBusinessStore((s) => s.ownBizCheckedForUin);
  const markOwnBizChecked = useBusinessStore((s) => s.markOwnBizChecked);
  const clearOwnBizChecked = useBusinessStore((s) => s.clearOwnBizChecked);
  const isBusinessAccount = Boolean(ownBizProfile?.is_business && ownBizProfile.user_id === ownUin);

  useEffect(() => {
    if (!settingsOpen) return;
    if (activeSettingsTab === "account") {
      void refreshSavedAccounts();
    }
  }, [settingsOpen, activeSettingsTab, refreshSavedAccounts]);

  useEffect(() => {
    if (!settingsOpen || !loggedIn || !ownUin) return;
    if (ownBizCheckedForUin === ownUin) return;
    markOwnBizChecked(ownUin);
    void fetchBizAccount(ownUin).catch((err) => {
      clearOwnBizChecked();
      console.debug("[zBusiness] probe failed:", err);
    });
  }, [settingsOpen, loggedIn, ownUin, ownBizCheckedForUin, markOwnBizChecked, clearOwnBizChecked]);

  if (!settingsOpen || !settings) return null;

  const effectiveTab: SettingsTab =
    activeSettingsTab === "business" && !isBusinessAccount ? "general" : activeSettingsTab;
  const visibleTabs = isBusinessAccount
    ? SETTINGS_TABS
    : SETTINGS_TABS.filter((item) => item.id !== "business");
  const ActiveTabContent = TAB_COMPONENTS[effectiveTab];

  return (
    <Dialog open={settingsOpen} onOpenChange={(open) => !open && setSettingsOpen(false)}>
      <DialogContent
        className="flex h-[min(42rem,calc(100vh-2rem))] w-[min(46rem,calc(100vw-2rem))] max-w-[min(46rem,calc(100vw-2rem))] flex-row gap-0 overflow-hidden rounded-lg p-0"
        showCloseButton={false}
      >
        <Tabs
          orientation="vertical"
          value={effectiveTab}
          onValueChange={(value) => setSettingsOpen(true, value as SettingsTab)}
          className="w-44 shrink-0 flex-col gap-0 overflow-y-auto bg-card px-2 py-4 sm:w-48"
        >
          <DialogTitle className="mb-2 px-2 text-lg font-medium text-foreground">
            Cài đặt
          </DialogTitle>

          <TabsList variant="line" className="w-full gap-0.5 p-0">
            {visibleTabs.map((item) => {
              const Icon = item.icon;
              return (
                <TabsTrigger
                  key={item.id}
                  value={item.id}
                  className="h-9 flex-none gap-2.5 rounded-md px-2.5 text-sm font-normal text-foreground after:hidden hover:bg-accent/60 data-active:bg-accent data-active:text-foreground"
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
            aria-label="Đóng cài đặt"
            onClick={() => setSettingsOpen(false)}
            className="absolute top-3 right-3 z-10 inline-flex h-6 w-6 cursor-pointer items-center justify-center rounded-md text-muted-foreground hover:bg-accent hover:text-foreground"
          >
            <X className="h-4.5 w-4.5" aria-hidden="true" />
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

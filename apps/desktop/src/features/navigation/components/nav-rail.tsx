import { isCloudThread } from "@/shared/domain/threads";
import { useState } from "react";
import {
  Bug,
  Cloud,
  Database,
  FolderOpen,
  LogOut,
  MessageSquare,
  Moon,
  Settings,
  Smartphone,
  Sun,
  User,
  Users,
} from "lucide-react";
import { Badge } from "@/shared/ui/badge";
import { Button } from "@/shared/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuSub,
  DropdownMenuSubContent,
  DropdownMenuSubTrigger,
  DropdownMenuTrigger,
} from "@/shared/ui/dropdown-menu";
import { getIpcClient } from "@/shared/api/ipc";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/shared/ui/tooltip";
import { UserAvatar } from "@/shared/ui/user-avatar";
import { cn } from "cn";
import {
  selectTotalUnreadCount,
  useAuthStore,
  useChatStore,
  useSettingsStore,
  useUIStore,
} from "@/stores";

function RailBtn({
  active = false,
  label,
  onClick,
  children,
  badge,
}: {
  active?: boolean;
  label: string;
  onClick?: () => void;
  children: React.ReactNode;
  badge?: number;
}) {
  return (
    <Tooltip>
      <TooltipTrigger
        render={
          <Button
            type="button"
            variant="ghost"
            size="icon"
            onClick={onClick}
            aria-label={label}
            aria-current={active ? "page" : undefined}
            className={cn(
              "relative flex h-10 w-10 cursor-pointer items-center justify-center rounded-md transition-colors duration-150 select-none",
              active
                ? "bg-accent text-foreground"
                : "text-muted-foreground hover:bg-accent/70 hover:text-foreground",
            )}
          />
        }
      >
        {children}
        {badge != null && badge > 0 && (
          <Badge className="absolute -top-1 -right-1 h-4 min-w-4 border-transparent bg-destructive px-1 text-[10px] leading-none font-semibold text-destructive-foreground tabular-nums ring-2 ring-rail">
            {badge > 99 ? "99+" : badge}
          </Badge>
        )}
      </TooltipTrigger>
      <TooltipContent side="right">{label}</TooltipContent>
    </Tooltip>
  );
}

function SettingsMenu({ isDark }: { isDark: boolean }) {
  const updateSettings = useSettingsStore((s) => s.updateSettings);
  const setIsSyncing = useChatStore((s) => s.setIsSyncing);
  const devMode = useUIStore((s) => s.devMode);
  const setSettingsOpen = useUIStore((s) => s.setSettingsOpen);
  const setPhoneSyncOpen = useUIStore((s) => s.setPhoneSyncOpen);
  const setDevToolsOpen = useUIStore((s) => s.setDevToolsOpen);
  const [open, setOpen] = useState(false);
  const toggleTheme = () => {
    void updateSettings({ theme_mode: isDark ? "light" : "dark" });
  };

  return (
    <DropdownMenu open={open} onOpenChange={setOpen}>
      <Tooltip>
        <TooltipTrigger
          render={
            <DropdownMenuTrigger
              render={
                <Button
                  type="button"
                  variant="ghost"
                  size="icon"
                  aria-label="Cài đặt"
                  className={cn(
                    "relative flex h-10 w-10 cursor-pointer items-center justify-center rounded-md transition-colors duration-150 select-none",
                    open
                      ? "bg-accent text-foreground"
                      : "text-muted-foreground hover:bg-accent/70 hover:text-foreground",
                  )}
                />
              }
            />
          }
        >
          <Settings className="h-5 w-5" strokeWidth={open ? 2.25 : 1.75} />
        </TooltipTrigger>
        <TooltipContent side="right">Cài đặt</TooltipContent>
      </Tooltip>
      <DropdownMenuContent side="right" align="end" sideOffset={8} className="min-w-49">
        <DropdownMenuItem onClick={() => setSettingsOpen(true, "account")}>
          <User className="h-4 w-4 shrink-0 opacity-70" />
          Thông tin tài khoản
        </DropdownMenuItem>

        <DropdownMenuItem onClick={() => setSettingsOpen(true, "general")}>
          <Settings className="h-4 w-4 shrink-0 opacity-70" />
          Cài đặt
        </DropdownMenuItem>
        <DropdownMenuSeparator />

        <DropdownMenuSub>
          <DropdownMenuSubTrigger>
            <Database className="h-4 w-4 shrink-0 opacity-70" />
            Dữ liệu
          </DropdownMenuSubTrigger>
          <DropdownMenuSubContent sideOffset={4}>
            <DropdownMenuItem onClick={() => setIsSyncing(true)}>
              <Cloud className="h-4 w-4 shrink-0 opacity-60" />
              Đồng bộ zCloud
            </DropdownMenuItem>
            <DropdownMenuItem onClick={() => setPhoneSyncOpen(true)}>
              <Smartphone className="h-4 w-4 shrink-0 opacity-60" />
              Đồng bộ tin nhắn từ điện thoại
            </DropdownMenuItem>
          </DropdownMenuSubContent>
        </DropdownMenuSub>
        <DropdownMenuSeparator />

        <DropdownMenuItem onClick={toggleTheme}>
          {isDark ? (
            <Sun className="h-4 w-4 shrink-0 opacity-60" />
          ) : (
            <Moon className="h-4 w-4 shrink-0 opacity-60" />
          )}
          {isDark ? "Giao diện sáng" : "Giao diện tối"}
        </DropdownMenuItem>

        {devMode && (
          <DropdownMenuItem onClick={() => setDevToolsOpen(true)}>
            <Bug className="h-4 w-4 shrink-0 opacity-60" />
            Công cụ nhà phát triển
          </DropdownMenuItem>
        )}

        <DropdownMenuSeparator />

        <DropdownMenuItem variant="destructive" onClick={() => void getIpcClient().logout()}>
          <LogOut className="h-4 w-4 shrink-0 opacity-80" />
          Đăng xuất
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

export function NavRail() {
  const uin = useAuthStore((s) => s.uin);
  const displayName = useAuthStore((s) => s.displayName);
  const avatar = useAuthStore((s) => s.avatar);
  const activeSection = useUIStore((s) => s.activeSection);
  const setActiveSection = useUIStore((s) => s.setActiveSection);
  const setSettingsOpen = useUIStore((s) => s.setSettingsOpen);
  const setProfileModalUser = useUIStore((s) => s.setProfileModalUser);
  const setInChatSearchOpen = useUIStore((s) => s.setInChatSearchOpen);
  const setThreadsSidebarOpen = useUIStore((s) => s.setThreadsSidebarOpen);
  const toggleThreadsSidebar = useUIStore((s) => s.toggleThreadsSidebar);
  const showToast = useUIStore((s) => s.showToast);
  const settings = useSettingsStore((s) => s.settings);
  const selectThread = useChatStore((s) => s.selectThread);
  const setIsSyncing = useChatStore((s) => s.setIsSyncing);

  const totalUnread = useChatStore(selectTotalUnreadCount);
  const isDark = (settings?.theme_mode ?? "dark") !== "light";

  const openCloudThread = () => {
    const cloud = useChatStore.getState().threads.find((t) => !t.is_group && isCloudThread(t));
    if (cloud) {
      setActiveSection("chat");
      setInChatSearchOpen(false);
      selectThread(cloud.id);
    } else {
      showToast("Chưa tìm thấy hội thoại Cloud của tôi");
    }
  };
  return (
    <aside
      aria-label="Thanh điều hướng chính"
      className="flex h-full w-16 shrink-0 flex-col items-center justify-between border-r border-border bg-rail py-4 text-rail-foreground"
    >
      <div className="flex w-full flex-col items-center gap-5">
        <Tooltip>
          <TooltipTrigger
            render={
              <Button
                type="button"
                variant="ghost"
                size="icon"
                aria-label={displayName || "Tài khoản"}
                onClick={() => {
                  if (uin) {
                    setProfileModalUser({
                      userId: uin,
                      name: displayName || "Tài khoản",
                      avatar: avatar || undefined,
                    });
                  } else {
                    setSettingsOpen(true, "account");
                  }
                }}
                className="relative h-auto w-auto cursor-pointer rounded-full p-0 ring-1 ring-border transition-shadow hover:bg-transparent hover:ring-ring"
              />
            }
          >
            <UserAvatar
              id={uin || "self"}
              name={displayName || "Me"}
              avatarUrl={avatar}
              size={40}
            />
          </TooltipTrigger>
          <TooltipContent side="right">{displayName || "Tài khoản"}</TooltipContent>
        </Tooltip>

        <nav className="flex w-full flex-col items-center gap-1.5 px-2">
          <RailBtn
            active={activeSection === "chat"}
            label="Tin nhắn"
            onClick={() => {
              if (activeSection === "chat") {
                toggleThreadsSidebar();
              } else {
                setActiveSection("chat");
                setThreadsSidebarOpen(true);
              }
            }}
            badge={totalUnread}
          >
            <MessageSquare
              className="h-5 w-5"
              strokeWidth={activeSection === "chat" ? 2.25 : 1.75}
            />
          </RailBtn>

          <RailBtn
            active={activeSection === "contacts"}
            label="Danh bạ"
            onClick={() => setActiveSection("contacts")}
          >
            <Users className="h-5 w-5" strokeWidth={activeSection === "contacts" ? 2.25 : 1.75} />
          </RailBtn>

          <RailBtn label="Cloud của tôi" onClick={openCloudThread}>
            <FolderOpen className="h-5 w-5" strokeWidth={1.75} />
          </RailBtn>
        </nav>
      </div>

      <div className="flex w-full flex-col items-center gap-1.5 px-2">
        <RailBtn label="zCloud" onClick={() => setIsSyncing(true)}>
          <Cloud className="h-5 w-5" strokeWidth={1.75} />
        </RailBtn>

        <SettingsMenu isDark={isDark} />
      </div>
    </aside>
  );
}

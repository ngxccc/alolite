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
import { logout } from "@/shared/commands";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/shared/ui/tooltip";
import { UserAvatar } from "@/shared/ui/user-avatar";
import { cn } from "cn";
import {
  useAuthStore,
  useChatStore,
  useMediaCacheStore,
  useSettingsStore,
  useUIStore,
} from "@/stores";
import { threadUnreadCount } from "@/features/threads/utils/threads";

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
            variant={active ? "default" : "ghost"}
            size="icon"
            onClick={onClick}
            aria-label={label}
            aria-current={active ? "page" : undefined}
            className={cn(
              "relative flex h-10 w-10 cursor-pointer items-center justify-center rounded-md transition-colors duration-150 select-none",
              active
                ? "bg-primary text-primary-foreground shadow-sm"
                : "text-muted-foreground hover:bg-accent hover:text-accent-foreground",
            )}
          />
        }
      >
        {children}
        {badge != null && badge > 0 && (
          <Badge className="absolute -top-1 -right-1 h-4 min-w-4 border-transparent bg-red-600 px-1 text-[10px] leading-none font-semibold text-white tabular-nums ring-2 ring-rail">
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
                  variant={open ? "default" : "ghost"}
                  size="icon"
                  aria-label="Cài đặt"
                  className={cn(
                    "relative flex h-10 w-10 cursor-pointer items-center justify-center rounded-md transition-colors duration-150 select-none focus-visible:outline-none",
                    open
                      ? "bg-primary text-primary-foreground shadow-sm"
                      : "text-muted-foreground hover:bg-accent hover:text-accent-foreground",
                  )}
                />
              }
            />
          }
        >
          <Settings className="h-5 w-5" />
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

        <DropdownMenuItem variant="destructive" onClick={() => void logout()}>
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
  const mediaCache = useMediaCacheStore((s) => s.mediaCache);
  const activeSection = useUIStore((s) => s.activeSection);
  const setActiveSection = useUIStore((s) => s.setActiveSection);
  const setSettingsOpen = useUIStore((s) => s.setSettingsOpen);
  const setInChatSearchOpen = useUIStore((s) => s.setInChatSearchOpen);
  const setThreadsSidebarOpen = useUIStore((s) => s.setThreadsSidebarOpen);
  const toggleThreadsSidebar = useUIStore((s) => s.toggleThreadsSidebar);
  const showToast = useUIStore((s) => s.showToast);
  const threads = useChatStore((s) => s.threads);
  const settings = useSettingsStore((s) => s.settings);
  const selectThread = useChatStore((s) => s.selectThread);
  const setIsSyncing = useChatStore((s) => s.setIsSyncing);

  const totalUnread = threads.reduce((sum, t) => sum + threadUnreadCount(t), 0);
  const isDark = (settings?.theme_mode ?? "dark") !== "light";

  const openCloudThread = () => {
    const cloud = threads.find((t) => !t.is_group && t.name.includes("Cloud của tôi"));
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
                onClick={() => setSettingsOpen(true, "account")}
                className="relative h-auto w-auto cursor-pointer rounded-full p-0 ring-1 ring-border transition hover:bg-transparent hover:ring-ring focus-visible:outline-none"
              />
            }
          >
            <UserAvatar
              id={uin || "self"}
              name={displayName || "Me"}
              avatarUrl={avatar}
              size={40}
              mediaCache={mediaCache}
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

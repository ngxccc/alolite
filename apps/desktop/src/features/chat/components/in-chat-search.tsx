import { Search, X } from "lucide-react";
import { Button } from "@/shared/ui/button";
import { Input } from "@/shared/ui/input";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/shared/ui/tooltip";

interface InChatSearchProps {
  isOpen: boolean;
  query: string;
  onOpen: () => void;
  onClose: () => void;
  onQueryChange: (query: string) => void;
}

export function InChatSearch({ isOpen, query, onOpen, onClose, onQueryChange }: InChatSearchProps) {
  if (isOpen) {
    return (
      <div className="relative flex w-56 items-center">
        <Search
          className="pointer-events-none absolute left-2.5 h-4 w-4 text-muted-foreground"
          aria-hidden="true"
        />
        <Input
          autoFocus
          aria-label="Tìm trong cuộc trò chuyện"
          value={query}
          onChange={(e) => onQueryChange(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Escape") {
              e.preventDefault();
              onClose();
            }
          }}
          placeholder="Tìm trong cuộc trò chuyện…"
          className="h-8 pr-8 pl-8 text-sm"
        />
        <Button
          type="button"
          variant="ghost"
          size="icon-xs"
          aria-label="Đóng tìm kiếm"
          onClick={onClose}
          className="absolute right-1.5 inline-flex h-5 w-5 cursor-pointer items-center justify-center rounded p-0 text-muted-foreground hover:text-foreground"
        >
          <X className="h-3.5 w-3.5" aria-hidden="true" />
        </Button>
      </div>
    );
  }

  return (
    <Tooltip>
      <TooltipTrigger
        render={
          <Button
            variant="ghost"
            size="icon"
            aria-label="Tìm kiếm tin nhắn"
            className="h-8 w-8 text-muted-foreground hover:text-foreground"
            onClick={onOpen}
          >
            <Search className="h-5 w-5" aria-hidden="true" />
          </Button>
        }
      />
      <TooltipContent>Tìm kiếm tin nhắn</TooltipContent>
    </Tooltip>
  );
}

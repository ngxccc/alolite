import { Check } from "lucide-react";
import { Button } from "@/shared/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/shared/ui/dropdown-menu";
import { cn } from "cn";

interface ReminderRsvpDropdownProps {
  myResponse: number;
  pending: boolean;
  onRespond: (responseType: 1 | 2) => void | Promise<void>;
  triggerClassName?: string;
}

export function ReminderRsvpDropdown({
  myResponse,
  pending,
  onRespond,
  triggerClassName,
}: ReminderRsvpDropdownProps) {
  return (
    <DropdownMenu>
      <DropdownMenuTrigger
        render={
          <Button
            type="button"
            variant="link"
            size="xs"
            disabled={pending}
            className={cn("h-auto shrink-0 px-0 py-0 text-xs font-medium", triggerClassName)}
          />
        }
      >
        {myResponse === 0 ? "Phản hồi" : "Thay đổi"}
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end">
        <DropdownMenuGroup>
          <DropdownMenuLabel>Thay đổi lựa chọn</DropdownMenuLabel>
          <DropdownMenuSeparator />
          <DropdownMenuItem onClick={() => void onRespond(1)}>
            <span className="flex-1">Tham gia</span>
            {myResponse === 1 ? (
              <Check className="h-3.5 w-3.5 text-primary" aria-hidden="true" />
            ) : null}
          </DropdownMenuItem>
          <DropdownMenuItem onClick={() => void onRespond(2)}>
            <span className="flex-1">Từ chối</span>
            {myResponse === 2 ? (
              <Check className="h-3.5 w-3.5 text-primary" aria-hidden="true" />
            ) : null}
          </DropdownMenuItem>
        </DropdownMenuGroup>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

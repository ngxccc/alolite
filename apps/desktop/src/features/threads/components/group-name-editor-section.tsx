import { useEffect, useState } from "react";
import { Check } from "lucide-react";
import { formatIpcError, getIpcClient } from "@/shared/api/ipc";
import { canManageGroupProfile, validateGroupName } from "@/shared/domain/group-profile";
import type { GroupMemberRole } from "@/shared/domain/threads";
import { Button } from "@/shared/ui/button";
import { Input } from "@/shared/ui/input";
import { Label } from "@/shared/ui/label";
import { useUIStore } from "@/stores";

interface GroupNameEditorSectionProps {
  groupId: string;
  currentName: string;
  myRole: GroupMemberRole;
}

export function GroupNameEditorSection({
  groupId,
  currentName,
  myRole,
}: GroupNameEditorSectionProps) {
  const showToast = useUIStore((s) => s.showToast);
  const canEdit = canManageGroupProfile(myRole);
  const [draft, setDraft] = useState(currentName);
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    setDraft(currentName);
  }, [currentName]);

  if (!canEdit) {
    return null;
  }

  const check = validateGroupName(draft, currentName);

  const handleSave = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!check.valid || saving) return;
    setSaving(true);
    try {
      await getIpcClient().updateGroupName(groupId, check.normalized);
      showToast("Đã cập nhật tên nhóm.", "success");
    } catch (err) {
      showToast(formatIpcError(err), "error");
    } finally {
      setSaving(false);
    }
  };

  return (
    <form onSubmit={(e) => void handleSave(e)} className="border-b border-border px-4 py-3">
      <div className="mb-2">
        <Label htmlFor="group-manage-name-input" className="text-xs font-semibold text-foreground">
          Tên nhóm
        </Label>
      </div>
      <div className="flex items-center gap-2">
        <Input
          id="group-manage-name-input"
          value={draft}
          maxLength={100}
          disabled={saving}
          onChange={(e) => setDraft(e.target.value)}
          placeholder="Nhập tên nhóm…"
          className="h-8 text-xs"
        />
        <Button
          type="submit"
          size="sm"
          disabled={!check.valid || saving}
          aria-label="Lưu tên nhóm"
          className="h-8 shrink-0"
        >
          <Check className="h-3.5 w-3.5" aria-hidden="true" />
          Lưu
        </Button>
      </div>
      {check.error ? <p className="mt-1 text-[11px] text-destructive">{check.error}</p> : null}
    </form>
  );
}

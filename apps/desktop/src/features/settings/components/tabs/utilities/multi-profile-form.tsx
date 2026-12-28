import { useState } from "react";
import { getIpcClient } from "@/shared/api/ipc";
import { Button } from "@/shared/ui/button";
import { Input } from "@/shared/ui/input";
import { Label } from "@/shared/ui/label";
import { SettingsSubView } from "../../primitives";

export function NewProfileFormView({
  initialName,
  onSaveName,
  onDone,
}: {
  initialName: string;
  onSaveName: (name: string) => void;
  onDone: () => void;
}) {
  const [profileNameDraft, setProfileNameDraft] = useState(initialName);

  return (
    <SettingsSubView
      title="Mở Profile mới"
      description="Nhập tên hồ sơ để mở cửa sổ AloLite tách biệt dữ liệu đăng nhập."
      backLabel="Tiện ích"
      onBack={onDone}
    >
      <form
        onSubmit={(e) => {
          e.preventDefault();
          const trimmed = profileNameDraft.trim();
          if (!trimmed) return;
          onSaveName(trimmed);
          onDone();
          void getIpcClient().spawnMultiProfile(trimmed);
        }}
        className="flex flex-col gap-3"
      >
        <div className="flex flex-col gap-1.5">
          <Label htmlFor="multi-profile-name">Tên profile</Label>
          <Input
            id="multi-profile-name"
            autoFocus
            value={profileNameDraft}
            onChange={(e) => setProfileNameDraft(e.target.value)}
            placeholder="vd. acc2"
          />
        </div>
        <div className="flex justify-end gap-2 pt-2">
          <Button type="button" variant="outline" onClick={onDone}>
            Hủy
          </Button>
          <Button type="submit" disabled={!profileNameDraft.trim()}>
            Mở cửa sổ
          </Button>
        </div>
      </form>
    </SettingsSubView>
  );
}

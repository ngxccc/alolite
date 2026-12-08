import { Button } from "@/shared/ui/button";
import { Input } from "@/shared/ui/input";
import { Label } from "@/shared/ui/label";
import { RadioGroup, RadioGroupItem } from "@/shared/ui/radio-group";
import { ScrollArea } from "@/shared/ui/scroll-area";
import { Textarea } from "@/shared/ui/textarea";

export function ProfileEditView({
  editName,
  onEditNameChange,
  editStatus,
  onEditStatusChange,
  editGender,
  onEditGenderChange,
  editDob,
  onEditDobChange,
  savingProfile,
  onCancel,
  onSave,
}: {
  editName: string;
  onEditNameChange: (value: string) => void;
  editStatus: string;
  onEditStatusChange: (value: string) => void;
  editGender: string;
  onEditGenderChange: (value: string) => void;
  editDob: string;
  onEditDobChange: (value: string) => void;
  savingProfile: boolean;
  onCancel: () => void;
  onSave: () => void;
}) {
  return (
    <ScrollArea className="max-h-[78vh]">
      <div className="flex flex-col gap-3 p-4">
        <div className="flex flex-col gap-1.5">
          <Label htmlFor="edit-profile-name" className="text-xs font-medium">
            Tên hiển thị
          </Label>
          <Input
            id="edit-profile-name"
            value={editName}
            onChange={(e) => onEditNameChange(e.target.value)}
            placeholder="Nhập tên hiển thị"
          />
        </div>

        <div className="flex flex-col gap-1.5">
          <Label htmlFor="edit-profile-status" className="text-xs font-medium">
            Tiểu sử
          </Label>
          <Textarea
            id="edit-profile-status"
            value={editStatus}
            onChange={(e) => onEditStatusChange(e.target.value)}
            placeholder="Nhập tiểu sử…"
            rows={2}
          />
        </div>

        <div className="flex flex-col gap-1.5">
          <span className="text-xs font-medium text-foreground">Giới tính</span>
          <RadioGroup value={editGender} onValueChange={onEditGenderChange} className="flex gap-5">
            <div className="flex items-center gap-2">
              <RadioGroupItem value="0" id="edit-gender-male" />
              <Label htmlFor="edit-gender-male" className="cursor-pointer text-sm font-normal">
                Nam
              </Label>
            </div>
            <div className="flex items-center gap-2">
              <RadioGroupItem value="1" id="edit-gender-female" />
              <Label htmlFor="edit-gender-female" className="cursor-pointer text-sm font-normal">
                Nữ
              </Label>
            </div>
          </RadioGroup>
        </div>

        <div className="flex flex-col gap-1.5">
          <Label htmlFor="edit-profile-dob" className="text-xs font-medium">
            Ngày sinh
          </Label>
          <Input
            id="edit-profile-dob"
            type="date"
            value={editDob}
            onChange={(e) => onEditDobChange(e.target.value)}
          />
        </div>

        <div className="mt-2 flex justify-end gap-2">
          <Button type="button" variant="outline" size="sm" onClick={onCancel}>
            Hủy
          </Button>
          <Button
            type="button"
            variant="default"
            size="sm"
            disabled={savingProfile || !editName.trim() || !editDob}
            onClick={onSave}
          >
            {savingProfile ? "Đang lưu…" : "Cập nhật"}
          </Button>
        </div>
      </div>
    </ScrollArea>
  );
}

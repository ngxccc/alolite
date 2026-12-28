import {
  Circle,
  Crop,
  Grid2x2,
  Hash,
  Highlighter,
  MousePointer2,
  MoveUpRight,
  Pencil,
  Square,
  Type,
} from "lucide-react";
import type { AnnotationTool, Point } from "@/features/chat/utils/annotation-model";

export interface ActiveTextDraft {
  position: Point;
  value: string;
  editingIndex: number | null;
}

export interface SizeControlConfig {
  label: string;
  value: number;
  min: number;
  max: number;
  presets: readonly number[];
  onChange: (value: number) => void;
}

export const TOOL_ITEMS: readonly {
  id: AnnotationTool;
  label: string;
  shortcut: string;
  Icon: typeof Pencil;
}[] = [
  { id: "select", label: "Chọn / Di chuyển", shortcut: "V", Icon: MousePointer2 },
  { id: "pen", label: "Vẽ tự do", shortcut: "P", Icon: Pencil },
  { id: "highlighter", label: "Bút dạ quang", shortcut: "H", Icon: Highlighter },
  { id: "rect", label: "Khung chữ nhật", shortcut: "R", Icon: Square },
  { id: "ellipse", label: "Hình elip / tròn", shortcut: "O", Icon: Circle },
  { id: "arrow", label: "Mũi tên", shortcut: "A", Icon: MoveUpRight },
  { id: "blur", label: "Làm mờ vùng nhạy cảm", shortcut: "B", Icon: Grid2x2 },
  { id: "text", label: "Chèn chữ", shortcut: "T", Icon: Type },
  { id: "callout", label: "Đánh số thứ tự", shortcut: "N", Icon: Hash },
  { id: "crop", label: "Cắt ảnh", shortcut: "C", Icon: Crop },
];

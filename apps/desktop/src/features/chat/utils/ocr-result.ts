/**
 * Pure OCR result normalization and summary helpers for local text extraction (#291).
 */

import type { OcrResult } from "@/shared/api/ipc";

export function normalizeOcrLines(result: OcrResult): string[] {
  if (result.lines.length > 0) {
    return result.lines.map((line) => line.text.trim()).filter((line) => line.length > 0);
  }
  return result.text
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter((line) => line.length > 0);
}

export function normalizeOcrText(result: OcrResult): string {
  return normalizeOcrLines(result).join("\n");
}

export function isOcrResultEmpty(result: OcrResult): boolean {
  return normalizeOcrLines(result).length === 0;
}

export function formatOcrLineSummary(result: OcrResult): string {
  const count = normalizeOcrLines(result).length;
  if (count === 0) {
    return "Không tìm thấy văn bản trong ảnh";
  }
  return `Đã nhận diện ${count} dòng văn bản`;
}

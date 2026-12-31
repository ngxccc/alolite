import { describe, expect, it } from "bun:test";
import type { OcrResult } from "@/shared/api/ipc";
import {
  formatOcrLineSummary,
  isOcrResultEmpty,
  normalizeOcrLines,
  normalizeOcrText,
} from "./ocr-result";

function makeResult(overrides: Partial<OcrResult>): OcrResult {
  return {
    text: "",
    engine: "tesseract",
    image_width: 800,
    image_height: 600,
    lines: [],
    ...overrides,
  };
}

describe("ocr-result (#291)", () => {
  it("normalizes non-empty lines from structured lines array first", () => {
    const result = makeResult({
      text: "fallback",
      lines: [
        { text: "  Xin chào  ", x: 0, y: 0, width: 100, height: 20 },
        { text: "   ", x: 0, y: 20, width: 10, height: 20 },
        { text: "AloLite OCR", x: 0, y: 40, width: 120, height: 20 },
      ],
    });
    expect(normalizeOcrLines(result)).toEqual(["Xin chào", "AloLite OCR"]);
    expect(normalizeOcrText(result)).toBe("Xin chào\nAloLite OCR");
    expect(isOcrResultEmpty(result)).toBe(false);
    expect(formatOcrLineSummary(result)).toBe("Đã nhận diện 2 dòng văn bản");
  });

  it("falls back to raw text when lines array is empty", () => {
    const result = makeResult({ text: "  Dòng 1 \r\n\n  Dòng 2  " });
    expect(normalizeOcrLines(result)).toEqual(["Dòng 1", "Dòng 2"]);
  });

  it("detects empty OCR results cleanly", () => {
    const result = makeResult({ text: "   \n  ", lines: [] });
    expect(isOcrResultEmpty(result)).toBe(true);
    expect(formatOcrLineSummary(result)).toBe("Không tìm thấy văn bản trong ảnh");
  });
});

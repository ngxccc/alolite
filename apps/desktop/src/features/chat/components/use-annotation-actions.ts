import { type Dispatch, type MutableRefObject, type SetStateAction } from "react";
import {
  formatIpcError,
  getIpcClient,
  type OcrLineDto,
  type OcrProgressDto,
} from "@/shared/api/ipc";
import {
  uint8ArrayToBase64,
  type AnnotationOp,
  type NormalizedRect,
} from "@/features/chat/utils/annotation-model";
import {
  exportAnnotatedPng,
  exportAnnotatedPngBlob,
} from "@/features/chat/utils/annotation-renderer";
import { useUIStore, type PendingAttachment } from "@/stores";

interface UseAnnotationActionsOptions {
  attachment: PendingAttachment;
  resolvedFileName: string;
  appliedCrop: NormalizedRect | null;
  imageRef: MutableRefObject<HTMLImageElement | null>;
  ocrRequestIdRef: MutableRefObject<number>;
  ocrLoading: boolean;
  ocrText: string | null;
  resolveOpsWithActiveTextDraft: () => readonly AnnotationOp[];
  setExporting: Dispatch<SetStateAction<boolean>>;
  setOcrLoading: Dispatch<SetStateAction<boolean>>;
  setOcrProgress: Dispatch<SetStateAction<OcrProgressDto | null>>;
  setOcrText: Dispatch<SetStateAction<string | null>>;
  setOcrLines: Dispatch<SetStateAction<OcrLineDto[]>>;
  setOcrEngine: Dispatch<SetStateAction<string>>;
  onClose: () => void;
  onConfirm: (next: PendingAttachment) => void;
}

export function useAnnotationActions({
  attachment,
  resolvedFileName,
  appliedCrop,
  imageRef,
  ocrRequestIdRef,
  ocrLoading,
  ocrText,
  resolveOpsWithActiveTextDraft,
  setExporting,
  setOcrLoading,
  setOcrProgress,
  setOcrText,
  setOcrLines,
  setOcrEngine,
  onClose,
  onConfirm,
}: UseAnnotationActionsOptions) {
  const handleCancelOcr = () => {
    if (!ocrLoading) return;
    ocrRequestIdRef.current += 1;
    setOcrLoading(false);
    setOcrProgress(null);
    void getIpcClient().cancelOcrExtraction();
    useUIStore.getState().showToast("Đã hủy nhận diện văn bản.", "info");
  };

  const handleRunOcr = async () => {
    const img = imageRef.current;
    if (!img || ocrLoading) return;
    const reqId = ocrRequestIdRef.current + 1;
    ocrRequestIdRef.current = reqId;
    setOcrLoading(true);
    setOcrProgress(null);
    try {
      const opsToExport = resolveOpsWithActiveTextDraft();
      const { bytes } = await exportAnnotatedPngBlob(img, opsToExport, appliedCrop);
      const result = await getIpcClient().extractTextFromImage(uint8ArrayToBase64(bytes));
      if (ocrRequestIdRef.current !== reqId) return;
      const extracted = result.text.trim();
      if (!extracted) {
        setOcrText(null);
        setOcrLines([]);
        useUIStore.getState().showToast("Không tìm thấy văn bản trong ảnh.", "info");
        return;
      }
      const offsetX = appliedCrop?.x ?? 0;
      const offsetY = appliedCrop?.y ?? 0;
      setOcrText(extracted);
      setOcrLines(
        result.lines.map((line) => ({
          ...line,
          x: line.x + offsetX,
          y: line.y + offsetY,
        })),
      );
      setOcrEngine(result.engine);
    } catch (err) {
      if (ocrRequestIdRef.current !== reqId) return;
      useUIStore.getState().showToast(formatIpcError(err), "error");
    } finally {
      if (ocrRequestIdRef.current === reqId) {
        setOcrLoading(false);
        setOcrProgress(null);
      }
    }
  };

  const handleCopyOcrText = async () => {
    if (!ocrText) return;
    try {
      await navigator.clipboard.writeText(ocrText);
      useUIStore.getState().showToast("Đã sao chép văn bản.", "info");
    } catch {
      useUIStore.getState().showToast("Không thể sao chép văn bản vào bộ nhớ tạm.", "error");
    }
  };

  const handleCopyPng = async () => {
    const img = imageRef.current;
    if (!img) return;
    setExporting(true);
    try {
      const opsToExport = resolveOpsWithActiveTextDraft();
      const { blob } = await exportAnnotatedPngBlob(img, opsToExport, appliedCrop);
      if (typeof ClipboardItem !== "undefined") {
        await navigator.clipboard.write([new ClipboardItem({ "image/png": blob })]);
        useUIStore.getState().showToast("Đã sao chép ảnh vào bộ nhớ tạm.", "success");
      } else {
        useUIStore.getState().showToast("Trình duyệt không hỗ trợ sao chép ảnh trực tiếp.", "info");
      }
    } catch {
      useUIStore.getState().showToast("Không thể sao chép ảnh vào bộ nhớ tạm.", "error");
    } finally {
      setExporting(false);
    }
  };

  const handleDownloadPng = async () => {
    const img = imageRef.current;
    if (!img) return;
    setExporting(true);
    try {
      const opsToExport = resolveOpsWithActiveTextDraft();
      const { previewUrl } = await exportAnnotatedPng(img, opsToExport, appliedCrop);
      const link = document.createElement("a");
      link.href = previewUrl;
      link.download = resolvedFileName;
      link.click();
      window.setTimeout(() => URL.revokeObjectURL(previewUrl), 2000);
      useUIStore.getState().showToast(`Đã tải xuống ${resolvedFileName}.`, "success");
    } catch {
      useUIStore.getState().showToast("Không thể xuất tệp ảnh PNG.", "error");
    } finally {
      setExporting(false);
    }
  };

  const handleConfirm = async () => {
    const img = imageRef.current;
    if (!img) {
      onClose();
      return;
    }
    const opsToExport = resolveOpsWithActiveTextDraft();
    const fileNameChanged = resolvedFileName !== attachment.fileName;
    if (opsToExport.length === 0 && !appliedCrop && !fileNameChanged) {
      onClose();
      return;
    }
    if (opsToExport.length === 0 && !appliedCrop && fileNameChanged) {
      onConfirm({
        ...attachment,
        fileName: resolvedFileName,
      });
      return;
    }
    setExporting(true);
    try {
      const { bytes, previewUrl } = await exportAnnotatedPng(img, opsToExport, appliedCrop);
      onConfirm({
        fileName: resolvedFileName,
        bytes,
        previewUrl,
      });
    } catch {
      useUIStore.getState().showToast("Không thể lưu ảnh đã chỉnh sửa.", "error");
    } finally {
      setExporting(false);
    }
  };

  return {
    handleCancelOcr,
    handleRunOcr,
    handleCopyOcrText,
    handleCopyPng,
    handleDownloadPng,
    handleConfirm,
  };
}

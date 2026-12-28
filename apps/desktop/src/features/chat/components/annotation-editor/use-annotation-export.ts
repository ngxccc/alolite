import { useCallback, useState, type RefObject } from "react";
import { type AnnotationOp, type NormalizedRect } from "@/features/chat/utils/annotation-model";
import {
  exportAnnotatedPng,
  exportAnnotatedPngBlob,
} from "@/features/chat/utils/annotation-renderer";
import { useUIStore, type PendingAttachment } from "@/stores";

interface UseAnnotationExportOptions {
  imageRef: RefObject<HTMLImageElement | null>;
  attachment: PendingAttachment;
  resolvedFileName: string;
  appliedCrop: NormalizedRect | null;
  resolveOpsWithActiveTextDraft: () => readonly AnnotationOp[];
  onConfirm: (next: PendingAttachment) => void;
  onClose: () => void;
}

export function useAnnotationExport({
  imageRef,
  attachment,
  resolvedFileName,
  appliedCrop,
  resolveOpsWithActiveTextDraft,
  onConfirm,
  onClose,
}: UseAnnotationExportOptions) {
  const [exporting, setExporting] = useState(false);

  const handleCopyPng = useCallback(async () => {
    const img = imageRef.current;
    if (!img) return;
    setExporting(true);
    try {
      const { blob } = await exportAnnotatedPngBlob(
        img,
        resolveOpsWithActiveTextDraft(),
        appliedCrop,
      );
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
  }, [appliedCrop, imageRef, resolveOpsWithActiveTextDraft]);

  const handleDownloadPng = useCallback(async () => {
    const img = imageRef.current;
    if (!img) return;
    setExporting(true);
    try {
      const { previewUrl } = await exportAnnotatedPng(
        img,
        resolveOpsWithActiveTextDraft(),
        appliedCrop,
      );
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
  }, [appliedCrop, imageRef, resolveOpsWithActiveTextDraft, resolvedFileName]);

  const handleConfirm = useCallback(async () => {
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
      onConfirm({ ...attachment, fileName: resolvedFileName });
      return;
    }
    setExporting(true);
    try {
      const { bytes, previewUrl } = await exportAnnotatedPng(img, opsToExport, appliedCrop);
      onConfirm({ fileName: resolvedFileName, bytes, previewUrl });
    } catch {
      useUIStore.getState().showToast("Không thể lưu ảnh đã chỉnh sửa.", "error");
    } finally {
      setExporting(false);
    }
  }, [
    appliedCrop,
    attachment,
    imageRef,
    onClose,
    onConfirm,
    resolveOpsWithActiveTextDraft,
    resolvedFileName,
  ]);

  return {
    exporting,
    handleCopyPng,
    handleDownloadPng,
    handleConfirm,
  };
}

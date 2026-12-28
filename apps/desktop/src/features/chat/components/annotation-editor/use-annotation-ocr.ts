import { useCallback, useEffect, useRef, useState, type RefObject } from "react";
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
import { exportAnnotatedPngBlob } from "@/features/chat/utils/annotation-renderer";
import { useUIStore } from "@/stores";

interface UseAnnotationOcrOptions {
  open: boolean;
  imageRef: RefObject<HTMLImageElement | null>;
  appliedCrop: NormalizedRect | null;
  resolveOpsWithActiveTextDraft: () => readonly AnnotationOp[];
}

export function useAnnotationOcr({
  open,
  imageRef,
  appliedCrop,
  resolveOpsWithActiveTextDraft,
}: UseAnnotationOcrOptions) {
  const ocrRequestIdRef = useRef(0);
  const [ocrLoading, setOcrLoading] = useState(false);
  const [ocrProgress, setOcrProgress] = useState<OcrProgressDto | null>(null);
  const [ocrText, setOcrText] = useState<string | null>(null);
  const [ocrLines, setOcrLines] = useState<OcrLineDto[]>([]);
  const [ocrEngine, setOcrEngine] = useState("");

  useEffect(() => {
    if (!open || !ocrLoading) return;
    let active = true;
    let unlisten: (() => void) | null = null;
    void getIpcClient()
      .listenOcrProgress((progress) => {
        if (active) setOcrProgress(progress);
      })
      .then((fn) => {
        if (active) {
          unlisten = fn;
        } else {
          fn();
        }
      });
    return () => {
      active = false;
      unlisten?.();
    };
  }, [open, ocrLoading]);

  const resetOcrState = useCallback(() => {
    setOcrText(null);
    setOcrLines([]);
    setOcrEngine("");
    setOcrProgress(null);
  }, []);

  const cleanupOcr = useCallback(() => {
    ocrRequestIdRef.current += 1;
    void getIpcClient().cancelOcrExtraction();
    setOcrLoading(false);
    setOcrProgress(null);
  }, []);

  const clearOcrResult = useCallback(() => {
    setOcrText(null);
    setOcrLines([]);
  }, []);

  const handleCancelOcr = useCallback(() => {
    if (!ocrLoading) return;
    ocrRequestIdRef.current += 1;
    setOcrLoading(false);
    setOcrProgress(null);
    void getIpcClient().cancelOcrExtraction();
    useUIStore.getState().showToast("Đã hủy nhận diện văn bản.", "info");
  }, [ocrLoading]);

  const handleRunOcr = useCallback(async () => {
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
  }, [appliedCrop, imageRef, ocrLoading, resolveOpsWithActiveTextDraft]);

  const handleCopyOcrText = useCallback(async () => {
    if (!ocrText) return;
    try {
      await navigator.clipboard.writeText(ocrText);
      useUIStore.getState().showToast("Đã sao chép văn bản.", "info");
    } catch {
      useUIStore.getState().showToast("Không thể sao chép văn bản vào bộ nhớ tạm.", "error");
    }
  }, [ocrText]);

  return {
    ocrLoading,
    ocrProgress,
    ocrText,
    ocrLines,
    ocrEngine,
    resetOcrState,
    cleanupOcr,
    clearOcrResult,
    handleCancelOcr,
    handleRunOcr,
    handleCopyOcrText,
  };
}

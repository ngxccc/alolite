import { useEffect, useState } from "react";
import { ImageOff } from "lucide-react";
import { getIpcClient } from "@/shared/api/ipc";
import { Button } from "@/shared/ui/button";
import { jxlToJpgUrl } from "@/shared/utils/text";
import { useMediaUrl } from "@/stores";

export function normalizePhotoThumbUrl(url: string): string {
  const trimmed = url.trim();
  if (!trimmed) return "";
  if (/^(?:data:|blob:|asset:\/\/|https?:\/\/asset\.localhost\/)/i.test(trimmed)) return trimmed;
  return jxlToJpgUrl(trimmed.replace(/^http:\/\//i, "https://"));
}

export function FeedPhotoThumb({
  url,
  cacheKey,
  senderName,
  onOpen,
}: {
  url: string;
  cacheKey: string;
  senderName: string;
  onOpen: (texKey: string, fullUrl: string) => void;
}) {
  const cachedThumb = useMediaUrl(cacheKey);
  const normalizedUrl = normalizePhotoThumbUrl(url);
  const preferred = cachedThumb || normalizedUrl;
  const [src, setSrc] = useState(preferred);
  const [failed, setFailed] = useState(false);
  const [coreFetchAttempted, setCoreFetchAttempted] = useState(false);

  useEffect(() => {
    setSrc(preferred);
    setFailed(false);
  }, [preferred]);

  useEffect(() => {
    setCoreFetchAttempted(false);
  }, [cacheKey]);

  return (
    <Button
      type="button"
      variant="ghost"
      aria-label={`Xem ảnh của ${senderName}`}
      onClick={() => onOpen(cacheKey, normalizedUrl)}
      className="aspect-square h-auto w-full overflow-hidden rounded border border-border bg-muted p-0 text-muted-foreground hover:opacity-90"
    >
      {src && !failed ? (
        <img
          src={src}
          alt=""
          loading="lazy"
          decoding="async"
          referrerPolicy="no-referrer"
          onError={() => {
            if (!coreFetchAttempted && normalizedUrl) {
              setCoreFetchAttempted(true);
              void getIpcClient()
                .fetchMediaImage(cacheKey, normalizedUrl)
                .then((ok) => {
                  if (!ok) setFailed(true);
                })
                .catch(() => {
                  setFailed(true);
                });
              return;
            }
            setFailed(true);
          }}
          className="h-full w-full object-cover"
        />
      ) : (
        <ImageOff className="h-4 w-4 text-muted-foreground/70" aria-hidden="true" />
      )}
    </Button>
  );
}

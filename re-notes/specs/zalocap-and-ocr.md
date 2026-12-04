# ZaloCap Screenshot Helper IPC, Annotation UX & ZOCRPIP1 OCR Protocol

Domain: `zalocap-ocr`
Last verified: 2026-12-04
Status: Reference
Evidence tags: **[O]** Observed directly in static artifact inspection (Zalo PC `26.11.20` Windows x64 & macOS Universal bundles: helper metadata, RTTI/symbols, strings, and linked frameworks), **[I]** Inferred from cross-referencing controller and helper components (not live-captured), **[U]** Unverified at runtime.

> **Clean-Room Compliance Notice (`docs/standards/compliance-and-ip.md`):** This document records only behavioral contracts, local IPC message schemas, capture/annotation state machines, binary pipe framing layouts, and C ABI boundaries. No decompiled source code, verbatim extracted JavaScript, disassembly dumps, memory addresses, or binary hashes are included.

---

## 1. Helper Architecture & Process Lifecycle [O, I]

`ZaloCap` is a standalone Qt5 GUI helper process spawned by the Electron controller to handle global screen capture, region selection, scroll capture, image annotation, and on-device OCR.

| Platform | Helper Artifact                                                             | Linked Frameworks / Subsystems                                                                       | OCR Transport                                                |
| :------- | :-------------------------------------------------------------------------- | :--------------------------------------------------------------------------------------------------- | :----------------------------------------------------------- |
| Windows  | `plugins/capture/ZaloCap.exe` (PE32)                                        | `Qt5Core`, `Qt5Gui`, `Qt5Widgets`, `Qt5Network`, `Qt5Svg`, `Qt5Xml`, `USER32`, `SHELL32`, `WTSAPI32` | Windows Named Pipe (`ZOCRPIP1`) via `zocr` ONNX Runtime host |
| macOS    | `ZaloHelper.app/Contents/MacOS/ZaloCap` (Mach-O Universal `x86_64`/`arm64`) | Qt5 frameworks, Cocoa / Screen Recording permissions                                                 | In-process `libzocr_vision.dylib` (Apple Vision Swift C-ABI) |

### Controller Lifecycle States [O]

- **Helper Process State**: `DIE` -> `RUNNING` <-> `BUSY` (guarded against concurrent sessions; single-instance coordination uses Qt `QLocalSocket` and `_shareMemScreenshot`).
- **Launch Modes**: `WithZalo`, `WithoutZalo`, `notdefined`.

---

## 2. Local IPC Contract (`zalo:*` / `cap:*`) [O, I]

### 2.1 Transport & Framing

- **Controller -> Helper (`stdin`)**: Newline-delimited UTF-8 JSON (`<json>\n`).
- **Helper -> Controller (`stdout`)**: Delimited UTF-8 JSON envelope framed by `@cap_resp@` and `@end_cap_resp@` markers (with CR/LF stripped prior to parsing).
- **Synchronization**: Commands sent before `cap:initSuccess` are queued or deferred; `zalo:recvAck` and `cap:recvReq` acknowledge request handoff.

### 2.2 Controller -> Helper Messages (`zalo:*`) [O]

| Channel                                              | Key Payload Fields                                                                                                                                                                                                | Purpose                                                                                            |
| :--------------------------------------------------- | :---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | :------------------------------------------------------------------------------------------------- |
| `zalo:capture`                                       | `language` (`"_en"` \| `"_vn"`), `enableSend2Me` (`0` \| `1`), `enableAccept` (`0` \| `1`), `viMyCloud`, `enMyCloud`                                                                                              | Starts an interactive capture session with locale and export button flags                          |
| `zalo:editPhoto`                                     | Image path / viewer dimensions                                                                                                                                                                                    | Opens the annotation editor on an existing image                                                   |
| `zalo:convertBitmap`                                 | Bitmap payload / target format                                                                                                                                                                                    | Requests bitmap conversion via the helper                                                          |
| `zalo:getDataClipboard` / `zalo:changeDataClipboard` | Clipboard payload                                                                                                                                                                                                 | Synchronizes clipboard image/text state                                                            |
| `zalo:recvAck`                                       | Request ID                                                                                                                                                                                                        | Acknowledges receipt of a helper response                                                          |
| `zalo:captureMultiStart`                             | `position`                                                                                                                                                                                                        | Initiates multi-page scroll capture at a viewport position                                         |
| `zalo:captureMultiDoneAPage`                         | `isLastPage`                                                                                                                                                                                                      | Acknowledges a captured scroll page and signals whether scrolling continues                        |
| `zalo:mergePhoto`                                    | `urls`                                                                                                                                                                                                            | Requests vertical stitching of captured scroll-capture pages                                       |
| `zalo:ocrAvailability`                               | `idReq`, `enabled`, `transport` (`"pipe"` \| platform engine), `pipeName`, `hostPid`, `pipeToken`, `canShareOCRContent`, `promo` (`screenshot`: `{ isEnabled, intervalHour, maxTrigger, maxExposure }`), `reason` | Delivers OCR availability, named-pipe connection credentials (Windows), and tooltip promotion caps |

### 2.3 Helper -> Controller Messages (`cap:*`) [O]

| Channel                                     | Key Payload Fields                                          | Purpose                                                               |
| :------------------------------------------ | :---------------------------------------------------------- | :-------------------------------------------------------------------- |
| `cap:initSuccess` / `cap:running`           | Status                                                      | Signals helper initialization complete and active capture state       |
| `cap:recvReq`                               | Request ID                                                  | Confirms receipt of a controller command                              |
| `cap:acceptScrs`                            | `data` (image path/payload)                                 | Commits captured/annotated screenshot to the active chat composer     |
| `cap:send2meScrs`                           | `data`                                                      | Sends screenshot directly to the user's "My Cloud" thread             |
| `cap:copyScrs` / `cap:saveScrs`             | `data`                                                      | Copies screenshot to OS clipboard or saves to disk                    |
| `cap:forwardScrs` / `cap:forwardTextScrs`   | `data`                                                      | Forwards captured image or extracted OCR text to another conversation |
| `cap:cancelScrs` / `cap:quitAction`         | Reason / status                                             | Cancels the current capture session or exits the helper               |
| `cap:getClipboard` / `cap:convertBitmap`    | Payload                                                     | Requests clipboard data or returns converted bitmap                   |
| `cap:captureAPage` / `cap:captureMultiDone` | Page data / completion                                      | Emits each scroll-capture page and signals end of multi-page capture  |
| `cap:mergePhoto`                            | `urls`                                                      | macOS scroll-capture stitch request/result                            |
| `cap:noPermission`                          | Permission type                                             | macOS Screen Recording permission denial notification                 |
| `cap:ocrRequest`                            | `idReq` (`ocr-<n>`)                                         | Queries controller for OCR availability and Windows pipe credentials  |
| `cap:logActionOcr` / `cap:logActionById`    | Action ID (`ocr_scan`, `ocr_select_text`, `ocr_copy`, etc.) | Reports capture/OCR UX telemetry                                      |
| `cap:osEvent`                               | OS event descriptor                                         | Forwards platform window/session events to controller                 |

---

## 3. Region-Selection (`R0..R4`) & Scroll-Capture (`P0..P5`) State Machines [O, I]

### 3.1 Region-Selection State Machine (`R0..R4`)

Directly backed by Qt state classes in `ZaloCap` (`ApplicationState`, `SelectAreaModeState`, `SelectingAreaState`, `AreaResizingState`, `EditModeState`):

```text
R0 (Idle) --[zalo:capture]--> R1 (SelectAreaModeState: full-screen frozen overlay, window hover)
  --[pointer down + drag]--> R2 (SelectingAreaState: rubber-band selection, w=%1#h=%2 HUD)
  --[pointer up]--> R4 (EditModeState: EditToolsBar + export/OCR actions)
  R4 <--[drag resize handle]--> R3 (AreaResizingState: adjust bounds)
  R1..R4 --[Esc / cap:cancelScrs]--> R0 (Idle)
```

| State | Observed Qt Class     | Behavioral Contract                                                                                 |
| :---- | :-------------------- | :-------------------------------------------------------------------------------------------------- |
| `R0`  | `ApplicationState`    | Helper idle (`cap:initSuccess` sent), waiting for `zalo:capture`                                    |
| `R1`  | `SelectAreaModeState` | Displays full-screen frozen desktop snapshot; tracks cursor for window/region hover                 |
| `R2`  | `SelectingAreaState`  | Active drag defines crop rectangle with live dimension indicator (`w=%1#h=%2`)                      |
| `R3`  | `AreaResizingState`   | Interactive edge/corner handle dragging adjusts the committed selection rectangle                   |
| `R4`  | `EditModeState`       | Anchors `EditToolsBar` around the selection; enables annotation tools, OCR, pin, and export actions |

### 3.2 Scroll-Capture State Machine (`P0..P5`) [O, I]

Backed by `SCApplicationContext` (`onActionCaptureMulti`, `onPageCaptured`, `onActionCaptureDoneAPage`) and `cap:captureAPage` / `zalo:captureMultiDoneAPage` / `cap:captureMultiDone`:

```text
P0 (Idle) --[zalo:captureMultiStart(position)]--> P1 (Viewport Locked)
  --> P2 (Capture Page: cap:captureAPage / onPageCaptured)
  --> P3 (Await Ack: zalo:captureMultiDoneAPage(isLastPage))
        |--[isLastPage == false]--> P2 (Advance scroll & capture next page)
        \--[isLastPage == true / user stop]--> P4 (Finalize & Stitch: cap:captureMultiDone / mergePhoto)
  --> P5 (Review / Export in EditModeState or cap:cancelScrs) --> P0
```

| State | Trigger / Signal                               | Behavioral Contract                                                        |
| :---- | :--------------------------------------------- | :------------------------------------------------------------------------- |
| `P0`  | Default                                        | Standard single-frame capture mode                                         |
| `P1`  | `zalo:captureMultiStart` (`position`)          | Locks target scroll region and initializes `SCApplicationContext`          |
| `P2`  | `cap:captureAPage`                             | Captures current viewport frame and emits page event to controller         |
| `P3`  | `zalo:captureMultiDoneAPage` (`isLastPage`)    | Waits for controller acknowledgment before advancing scroll or terminating |
| `P4`  | `cap:captureMultiDone` / `mergePhoto` (`urls`) | Ends page loop and stitches captured slices into a single tall image       |
| `P5`  | `EditModeState` / export                       | Presents stitched result for annotation, copy, save, or send               |

### 3.3 Annotation & OCR UX Contracts [O]

- **Drawing Tools** (observed state & action classes):
  - **Shapes**: Rectangle (`RectSelectingState` / `ZRect`), Ellipse/Circle (`EllipseSelectingState` / `ZEllipse` / `ZCircle`), Line (`LineSelectingState` / `ZSegment`), Arrow (`ArrowSelectingState` / `ZArrow`).
  - **Freehand & Auto-Shape**: Brush (`HandDrawOnProgressState` / `ActHandDrawing`) with optional shape snapping (`ActAutoShape` + `ZCircleValidator`, `ZEllipseValidator`, `ZRectValidator`, `ZSegmentValidator`, `ZShapeValidator`).
  - **Redaction**: Blur / mosaic region (`BlurAreaSelectingState` / `ActBlur`).
  - **Text**: Rich wrapped text box (`TextEditingState` / `ActText` / `WrapContentTextEdit`) with configurable `fontSize` and repositioning (`MovingTextState`, `MovingActionState`).
- **Toolbar & History Controls**: `EditToolsBar`, color swatches (`ColorButton`, `SelectedComboColorButon`), stroke/size slider (`ZSliderv2`), `Undo`/`Redo` action stack (`ZAction`), `Pin` floating window, and `ToastMessage` feedback.
- **OCR UX**: Triggered from the annotation toolbar (`cap:ocrRequest`); displays selectable text overlay and copy/share controls (`OcrManager`, `OcrResultDialog`, `OCR_COPY_SELECTION`, `OCR_SHARE_SELECTION` gated by `canShareOCRContent`). Promotional tooltip (`OcrTooltipBubble`) tracks `ocr/promoLastShownMs`, `ocr/totalTrigger`, and `ocr/totalExposure` against controller-supplied caps (`intervalHour`, `maxTrigger`, `maxExposure`).

---

## 4. Windows `ZOCRPIP1` Named-Pipe OCR Protocol [O, I]

On Windows, OCR runs in a dedicated native ONNX Runtime host process managed by `native/nativelibs/zocr/zocr.min.js`. `ZaloCap.exe` connects directly to the OCR host over a Windows Named Pipe after receiving credentials from the Electron controller.

### 4.1 Connection Handshake

1. `ZaloCap.exe` sends `cap:ocrRequest` (`ocr-<n>`) to the Electron controller.
2. The controller sends `PIPE_OPEN` (type `5`) with a freshly generated `pipeToken` to the `zocr` host and waits up to `5000 ms` for `PIPE_READY` (type `131`), receiving `{ pipeName, hostPid }`.
3. The controller replies to `ZaloCap.exe` via `zalo:ocrAvailability` with `{ enabled: true, transport: "pipe", pipeName, hostPid, pipeToken, canShareOCRContent, promo }`.
4. `ZaloCap.exe` connects to `pipeName` and authenticates using the `ZOCRPIP1` 8-byte ASCII protocol magic and `pipeToken`. Exact per-byte field ordering inside the `ZOCRPIP1` client pipe packet beyond the magic header and token check remains unverified at runtime [U].

### 4.2 Controller <-> `zocr` Host Binary Wire Framing [O]

All control and OCR frames between Electron (`zocr.min.js`) and the `zocr` host use little-endian length-prefixed envelopes:

```text
+--------------------+---------------------+------------------+-------------------+
| body_len (u32 LE)  | version (u16 LE = 1)| msg_type (u8)    | payload (N bytes) |
+--------------------+---------------------+------------------+-------------------+
```

| `msg_type` | Name         | Direction          | Payload Layout (Little-Endian)                                 |
| :--------- | :----------- | :----------------- | :------------------------------------------------------------- |
| `5`        | `PIPE_OPEN`  | Controller -> Host | `[u32 token_len][utf8 pipeToken]`                              |
| `6`        | `PIPE_CLOSE` | Controller -> Host | Empty (`0` bytes)                                              |
| `128`      | `RESULT`     | Host -> Controller | `[u64 req_id][u32 json_len][utf8 json]`                        |
| `131`      | `PIPE_READY` | Host -> Controller | `[u32 name_len][utf8 pipeName][u32 hostPid]`                   |
| `132`      | `PIPE_ERR`   | Host -> Controller | `[u32 msg_len][utf8 error]`                                    |
| `133`      | `PIPE_EVENT` | Host -> Controller | `[u8 event_kind][u32 client_pid][u32 detail_len][utf8 detail]` |

- **`PIPE_EVENT` `event_kind` values**: `1` (`CLIENT_CONNECTED`), `2` (`CLIENT_DISCONNECTED`), `3` (`CLIENT_REJECTED`), `4` (`CLOSED`).
- **Host Tuning Environment Variables [O]**: `ZOCR_AUTH_TOKEN`, `ZOCR_MAX_PIXEL_SIZE`, `ZOCR_MAX_PARALLEL_TASKS`, `ZOCR_ORT_TOPOLOGY_AFFINITY`, `ZOCR_TEXTLINE_ORIENTATION`, `ZOCR_TEXTLINE_ORIENTATION_THRESHOLD`, `ZOCR_TEXTLINE_ORIENTATION_PROBE`, `ZOCR_WORKING_SET_TRIM_MS`, `ZOCR_SESSION_IDLE_TTL_MS`, `ZOCR_LINE_SCORE_FILTER`, `ZOCR_LINE_SCORE_DET_MIN`, `ZOCR_LINE_SCORE_REC_MIN`.

---

## 5. macOS `libzocr_vision.dylib` Interface Boundary [O]

On macOS, `ZaloHelper.app/Contents/Frameworks/libzocr_vision.dylib` (Universal Mach-O `x86_64`/`arm64`, Swift) wraps Apple's Vision framework (`VNRecognizeTextRequest`, `VNImageRequestHandler`, `CGImageSource`) and exposes a C ABI.

### 5.1 Exported C ABI Symbols

| Symbol                            | Observed Signature / Parameters                                                                                                 | Contract                                                                                                                                       |
| :-------------------------------- | :------------------------------------------------------------------------------------------------------------------------------ | :--------------------------------------------------------------------------------------------------------------------------------------------- |
| `zocr_vision_availability`        | `() -> ...`                                                                                                                     | Queries whether Apple Vision OCR is available on the host macOS version                                                                        |
| `zocr_vision_supports_vietnamese` | `() -> bool`                                                                                                                    | Verifies whether Apple Vision supports Vietnamese recognition on the current macOS release                                                     |
| `zocr_vision_recognize_json`      | `(const char *image_path, const char *options_or_lang, uint32_t max_pixel_size) -> char *`                                      | Loads image via `CGImageSource` (optional thumbnail downscale via `kCGImageSourceThumbnailMaxPixelSize`) and returns heap-allocated UTF-8 JSON |
| `zocr_vision_recognize_bgra_json` | `(const void *pixels, uint32_t width, uint32_t height, uint32_t stride, uint64_t byte_length, uint32_t pixel_format) -> char *` | Serialized via internal `NSLock` (`bgraRecognizeLock`); wraps raw `BGRA8` buffer into `CGImage` and runs Vision text recognition               |
| `zocr_vision_free`                | `(char *json_ptr) -> void`                                                                                                      | Releases UTF-8 JSON string returned by the `recognize_*` functions                                                                             |

### 5.2 Input Validation & JSON Output Schema [O]

- **BGRA8 Validation Invariants**: Rejects null `pixels`, non-`BGRA8` pixel formats, zero `width` or `height`, dimensions exceeding maximum supported bounds, `stride % 4 != 0`, `stride < width * 4`, `stride * height` integer overflow, `byteLength != stride * height`, and allocations exceeding the maximum single-buffer cap.
- **JSON Output Schema**:
  - Success: `{ "ok": true, "lines": [{ "text": "<string>", "quad": [...], "confidence": <number>, "textAngleDegrees": <number> }] }` (exact top-level `ok` boolean and `quad` coordinate normalization inferred from serialization fallback and `VNRecognizedText::boundingBox` [I]).
  - Error: `{ "ok": false, "error": "<message>" }` (serialization fallback: `{"ok":false,"error":"failed to serialize response"}`).

---

## 6. Open Questions [U]

- Exact binary layout of the `ZOCRPIP1` client-to-host request/response frames exchanged directly between `ZaloCap.exe` and the `zocr` named pipe after `PIPE_OPEN`.
- Exact default numeric caps for `ZOCR_MAX_PIXEL_SIZE`, `ZOCR_MAX_PARALLEL_TASKS`, and maximum scroll-capture page count.
- Exact `quad` coordinate system (normalized `[0..1]` Vision bottom-left origin vs top-left pixel coordinates) returned by `libzocr_vision.dylib`.

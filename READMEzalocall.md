# Bộ tài liệu kỹ thuật ZaloCall

Bộ tài liệu gồm ba tệp:

| Tệp | Nội dung | Dành cho |
|---|---|---|
| `zalo-call-common.md` | Kiến trúc, kênh cục bộ, giao thức, máy trạng thái, SRTP, bộ mã hóa, điều khiển thích ứng, số liệu chẩn đoán | Người cần hiểu hành vi chung của cả hai bản |
| `zalo-call-windows.md` | Hồ sơ PE, phụ thuộc, named pipe, DXGI/GDI, DirectShow, Windows Audio Session, đóng gói và lỗi đặc thù Windows | Kỹ sư triển khai/phân tích bản Windows |
| `zalo-call-darwin.md` | Hồ sơ Mach-O universal, bundle, chữ ký/quyền, AF_UNIX, AVFoundation/CoreGraphics, VideoToolbox, TCC và lỗi đặc thù macOS | Kỹ sư triển khai/phân tích bản macOS |

## Thứ tự đọc

1. Đọc `zalo-call-common.md` để nắm mô hình chung.
2. Đọc tệp nền tảng tương ứng để nắm khác biệt và ràng buộc hệ điều hành.
3. Dùng bảng “Điểm chưa xác lập” để phân biệt phần đã kiểm chứng và phần cần kiểm tra động.

## Quy ước

Tài liệu mô tả hành vi và giao thức ở mức hợp đồng, đủ để vận hành, kiểm thử và đối chiếu; tài liệu không đủ để tái tạo chi tiết triển khai. Tài liệu không đi vào địa chỉ bộ nhớ hay cấu trúc bộ nhớ. Các nhãn Q, S, ? lần lượt là quan sát trực tiếp, suy luận có kiểm chứng chéo và chưa xác lập.

## Bản đồ nhanh

| Chủ đề | Windows | Darwin |
|---|---|---|
| Kênh cục bộ | Named pipe | AF_UNIX |
| Camera | DirectShow | AVFoundation |
| Màn hình | DXGI, GDI, Magnifier | CGDisplayStream, CGWindowList |
| Âm thanh | Windows Audio Session/Core Audio, WinMM | CoreAudio, AudioUnit |
| Mã hóa hình phần cứng | D3D11VA cho giải mã | VideoToolbox cho H.264/H.265 |
| Quyền hệ điều hành | Quyền thiết bị Windows; hạn chế phiên 0 | TCC: micro, camera, ghi màn hình |
| Đóng gói | PE32, Authenticode, có tệp ký hiệu gỡ lỗi | Mach-O universal, hardened runtime, không sandbox |

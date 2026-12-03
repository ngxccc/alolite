# ZaloCall — Hồ sơ kỹ thuật nền tảng Darwin

Tài liệu này bổ sung cho `zalo-call-common.md`. Phần dùng chung mô tả kiến trúc, giao thức, máy trạng thái, mã hóa và điều khiển phương tiện. Tài liệu này chỉ mô tả các đặc điểm riêng của bản macOS.

---

## 0. Phạm vi và artifact

| Hạng mục | Giá trị | Mức |
|---|---|---|
| Tệp phân tích | ZaloCall trong gói ứng dụng macOS | Q |
| Kích thước tệp thực thi | 37.114.976 byte | Q |
| Mã băm SHA-256 tệp thực thi | dd0990088cd060c8b3b01f4c8d3122e0c732de946c834b0a2b16feb3d2d10e6c | Q |
| Kiến trúc | Mach-O universal: x86_64 và arm64 | Q |
| Kích thước slice x86_64 | 19.959.728 byte | Q |
| Mã băm slice x86_64 | 057a12d00deebbb574356a5c50ab420037daf77b819d985c17d98d168a8762d5 | Q |
| Kích thước slice arm64 | 17.126.496 byte | Q |
| Mã băm slice arm64 | 75dd48586986f4a35b62873cf33bc0aad909b7753466e0250cf73e3cb2f44937 | Q |
| UUID slice x86_64 | 733d4738e2143791886e5f51fffd413a | Q |
| UUID slice arm64 | bfaec12a045538cb8c61e695766ee0d8 | Q |
| Hệ điều hành tối thiểu x86_64 | 10.13 | Q |
| Hệ điều hành tối thiểu arm64 | 11.0 | Q |
| SDK ghi nhận | 26.4 | Q |
| Thời điểm tệp | 2026-11-18 18:32:38 +07:00 | Q |
| Mã gói | com.vng.zalo.zalocall | Q |
| Kiểu gói | APPL | Q |
| Chế độ ứng dụng | Agent, không hiện Dock (`LSUIElement = 1`) | Q |
| Độ phân giải cao | Có (`NSHighResolutionCapable = True`) | Q |
| Chuyển đồ họa tự động | Có (`NSSupportsAutomaticGraphicsSwitching = True`) | Q |
| Tài nguyên phiên bản | Không có CFBundleShortVersionString và CFBundleVersion | Q |
| Ký hiệu gỡ lỗi | Nhiều tên biểu tượng C++ còn trong slice x86_64 | Q |

Slice phân tích chính: x86_64. Slice arm64 có mặt trong gói nhưng không được phân tích độc lập trong tài liệu này.

---

## 1. Cấu trúc gói ứng dụng

### 1.1. Bố cục

| Thành phần | Nội dung | Mức |
|---|---|---|
| MacOS | Tệp thực thi ZaloCall | Q |
| Frameworks | Các framework Qt và thư viện phụ | Q |
| PlugIns | Plugin nền tảng, âm thanh, phương tiện, ảnh, kiểu giao diện | Q |
| Resources | Tài nguyên giao diện, biểu tượng, cấu hình Qt | Q |
| _CodeSignature | Thông tin chữ ký gói | Q |
| Info.plist | Mô tả gói ứng dụng | Q |
| PkgInfo | Loại gói | Q |

### 1.2. Framework và thư viện trong gói

| Thành phần | Vai trò | Mức |
|---|---|---|
| QtCore | Hạ tầng chuỗi, thời gian, sự kiện | Q |
| QtGui | Đồ họa, sự kiện giao diện | Q |
| QtWidgets | Cửa sổ và điều khiển | Q |
| QtMultimedia, QtMultimediaWidgets | Phương tiện và hiển thị | Q |
| QtNetwork | Mạng mức ứng dụng | Q |
| QtWebSockets | Kênh WebSocket | Q |
| QtOpenGL | Kết xuất OpenGL | Q |
| QtSvg, QtXml, QtPrintSupport | Phụ trợ giao diện | Q |
| QtDBus | Có trong gói; chưa thấy liên kết trực tiếp trong slice x86_64 | Q/? |
| libzocr_vision.dylib | Thư viện phụ; vai trò chưa xác lập | ? |
| zalo.icns | Biểu tượng ứng dụng | Q |
| qt.conf | Ánh xạ thư mục plugin và tài nguyên Qt | Q |

### 1.3. Liên kết hệ thống

| Framework/thư viện | Vai trò | Mức |
|---|---|---|
| Cocoa, AppKit | Vòng đời ứng dụng, cửa sổ | Q |
| Foundation, CoreFoundation | Kiểu dữ liệu nền, chuỗi, thời gian | Q |
| SystemConfiguration | Trạng thái mạng hệ thống | Q |
| AVFoundation | Camera, quyền camera/micro | Q |
| AudioToolbox, AudioUnit, CoreAudio | Thu/phát và xử lý âm thanh | Q |
| CoreMedia, CoreVideo | Mẫu phương tiện, khung hình | Q |
| CoreGraphics, ApplicationServices | Đồ họa, chụp màn hình | Q |
| IOSurface | Chia sẻ bề mặt khung hình | Q |
| VideoToolbox | Mã hóa/giải mã phần cứng | Q |
| Metal, OpenGL | Kết xuất hình ảnh | Q |
| Carbon, DiskArbitration, IOKit | Tích hợp hệ thống | Q |
| AppleScriptKit, AppleScriptObjC | Có liên kết; vai trò chưa xác lập | ? |
| libc++, libSystem, libobjc | Hạ tầng thực thi | Q |

### 1.4. Thành phần tĩnh đáng chú ý

| Thành phần | Vai trò | Mức |
|---|---|---|
| WebRTC | RTP/RTCP, SRTP, jitter, mã hóa/giải mã, ước lượng băng thông | Q |
| VideoToolbox H.264/H.265 | Mã hóa/giải mã phần cứng | Q |
| x264/x265 | Mã hóa phần mềm | Q |
| OpenH264 | Nhóm SVC/simulcast, nội dung màn hình | Q |
| FFmpeg | Giải mã H.264/H.265 | Q |
| Crypto++ | Băm, mã hóa đối xứng, trao đổi khóa, chữ ký | Q |
| SRTP | Bảo vệ RTP/RTCP | Q |

---

## 2. Chữ ký, quyền khai báo và bảo vệ

### 2.1. Thông tin chữ ký

| Thuộc tính | Giá trị | Mức |
|---|---|---|
| Định danh chữ ký | com.vng.zalo.zalocall | Q |
| Team ID | CVB6BX97VM | Q |
| Hardened runtime | Bật | Q |
| Sandbox ứng dụng | Không bật | Q |
| Quyền camera | Có | Q |
| Quyền micro | Có | Q |
| Quyền JIT | Có | Q |
| Quyền bộ nhớ thực thi không ký | Có | Q |
| Kích thước vùng chữ ký x86_64 | 173.856 byte | Q |
| Kích thước vùng chữ ký arm64 | 52.640 byte | Q |
| Hiệu lực chữ ký | Chưa xác minh trong tài liệu | ? |

### 2.2. Mô tả gói

| Khóa | Giá trị | Mức |
|---|---|---|
| CFBundleExecutable | ZaloCall | Q |
| CFBundleIdentifier | com.vng.zalo.zalocall | Q |
| CFBundlePackageType | APPL | Q |
| CFBundleIconFile | zalo.icns | Q |
| CFBundleGetInfoString | Created by Qt/QMake | Q |
| LSMinimumSystemVersion | 10.13 | Q |
| LSUIElement | 1 | Q |
| NSHighResolutionCapable | True | Q |
| NSSupportsAutomaticGraphicsSwitching | True | Q |
| NSCameraUsageDescription | Có mô tả quyền camera | Q |
| NSMicrophoneUsageDescription | Có mô tả quyền micro | Q |

### 2.3. Điểm bất thường đóng gói

| Điểm | Quan sát | Hệ quả |
|---|---|---|
| Thiếu số phiên bản | Không có CFBundleShortVersionString và CFBundleVersion | Không thể đọc phiên bản từ gói; cần dùng mã băm/ngày dựng |
| Khóa ElectronAsarIntegrity | Trỏ tới `Resources/app.asar` với mã băm | Tệp app.asar không có trong gói; đây là metadata còn sót, không phải thành phần đang chạy |
| Thư viện zocr_vision | Có trong Frameworks | Vai trò chưa xác lập; cần kiểm tra động khi cần |
| QtDBus | Có trong Frameworks | Không thấy liên kết trực tiếp trong slice x86_64 |
| Ký hiệu C++ | Nhiều tên biểu tượng còn trong nhị phân | Tăng khả năng lộ cấu trúc nội bộ; nên cân nhắc khi phát hành |

---

## 3. Tiến trình và kênh cục bộ

### 3.1. Mô hình ứng dụng

| Thuộc tính | Giá trị | Mức |
|---|---|---|
| Kiểu ứng dụng | Agent, không hiện Dock | Q |
| Vòng đời | Ứng dụng Cocoa/AppKit với giao diện Qt | Q |
| Cửa sổ | Cửa sổ gọi, cửa sổ nhóm, cửa sổ thu nhỏ, cửa sổ chọn chia sẻ | Q |
| Hành vi nổi trên cùng | Có dấu hiệu cấu hình cửa sổ nổi khi khởi tạo cuộc gọi | S |
| Hiển thị đa màn hình | Có hỗ trợ chọn màn hình | Q |
| Chế độ toàn màn hình | Có | Q |

### 3.2. Kênh cục bộ

| Thuộc tính | Giá trị | Mức |
|---|---|---|
| Công nghệ | AF_UNIX, luồng | Q |
| Số kênh logic | Hai: gửi và nhận | Q |
| Định danh | Ba phần, phân tách bằng dấu chấm phẩy | Q |
| Đường dẫn | Hai tên kênh riêng cho gửi và nhận | Q |
| Chiều gửi | Tiến trình cuộc gọi ghi thông điệp vào kênh gửi | Q |
| Chiều nhận | Tiến trình cuộc gọi đọc thông điệp từ kênh nhận | Q |
| Độ dài lần đọc tối đa | 65.535 byte | Q |
| Kết thúc thông điệp | Ký tự kết thúc chuỗi | Q |
| Xác nhận | Bên nhận ghi lại chuỗi “ack” sau khi xử lý | Q |
| Mã hóa | AES-128-CBC, biểu diễn thập lục phân | Q |
| Lỗi thiếu kênh | “no send pipe”, “no recv pipe” | Q |
| Lỗi mã kênh | “wrong ipcId” | Q |
| Lỗi kết nối | “connect socket sender fail” | Q |

### 3.3. Trình tự kênh cục bộ

| Bước | Hành vi | Mức |
|---|---|---|
| 1 | Chia mã kênh thành ba phần | Q |
| 2 | Kết nối kênh gửi | Q |
| 3 | Khởi động luồng gửi | Q |
| 4 | Kết nối kênh nhận | Q |
| 5 | Khởi động luồng nhận | Q |
| 6 | Gửi thông điệp báo sẵn sàng | Q |
| 7 | Nhận cấu hình khởi tạo và các lệnh | Q |
| 8 | Gửi trạng thái, kết quả, sự kiện | Q |
| 9 | Nhận xác nhận sau mỗi thông điệp | Q |

### 3.4. Cấu hình và quyền khi khởi tạo

| Hành vi | Quan sát | Mức |
|---|---|---|
| Đường dẫn cấu hình | Thư mục nền + “/zalocall_config.ini” | Q |
| Cơ chế đọc | Cấu hình INI của Qt | Q |
| Kiểm tra quyền micro | Có, khi khởi tạo trên macOS Big Sur trở lên | Q |
| Kiểm tra quyền camera | Có, khi khởi tạo trên macOS Big Sur trở lên | Q |
| Kiểm tra quyền ghi màn hình | Có, khi bắt đầu chia sẻ | Q |
| Thông báo quyền | Hộp thoại riêng cho micro, camera, ghi màn hình | Q |
| Mở phần quyền | Có liên kết mở phần quyền riêng tư của hệ thống | Q |

---

## 4. Thu nhận hình ảnh

### 4.1. Camera

| Thuộc tính | Giá trị | Mức |
|---|---|---|
| Công nghệ | AVFoundation | Q |
| Phiên thu hình | Có | Q |
| Đầu ra mẫu hình | Có | Q |
| Định dạng thường gặp | 352×288, 640×480, 1280×720, mức thấp | Q |
| Sự kiện camera kết nối | Có | Q |
| Sự kiện camera ngắt kết nối | Có | Q |
| Trạng thái bận | Có thông báo | Q |
| Quyền camera | Kiểm tra qua AVFoundation | Q |

### 4.2. Màn hình

| Nguồn | Công nghệ | Ràng buộc | Quyền | Mức |
|---|---|---|---|---|
| Toàn bộ màn hình | CGDisplayStream | Cần quyền ghi màn hình; có bề mặt IOSurface | TCC | Q |
| Cửa sổ | CGWindowList | Cần quyền ghi màn hình; cửa sổ phải còn tồn tại | TCC | Q |
| Ứng dụng | Danh sách cửa sổ theo tiến trình | Cần quyền ghi màn hình | TCC | Q/S |
| Ảnh tĩnh | CGWindowListCreateImage | Dùng cho kiểm tra hoặc chụp | TCC | Q |

| Thuộc tính | Giá trị | Mức |
|---|---|---|
| ScreenCaptureKit | Không thấy thành phần tương ứng | ? |
| Kiểm tra quyền | Tạo luồng hiển thị nhỏ và kiểm tra danh sách cửa sổ | Q |
| Kết quả kiểm tra | Có luồng và thấy cửa sổ khác: được phép; còn lại: bị hạn chế | S |
| Kết xuất | OpenGL; có nhánh dự phòng khi không có OpenGL | Q |
| Metal | Có liên kết; vai trò chính xác chưa xác lập | ? |
| IOSurface | Có dùng cho khung hình màn hình | Q |

### 4.3. Đường ống chụp màn hình

| Giai đoạn | Hành vi | Mức |
|---|---|---|
| Liệt kê nguồn | Liệt kê màn hình và cửa sổ | Q |
| Chọn nguồn | Người dùng chọn trong giao diện | Q |
| Kiểm tra quyền | Kiểm tra quyền ghi màn hình trước khi chụp | Q |
| Khởi tạo | Tạo luồng chụp màn hình hoặc cửa sổ | Q |
| Chụp | Lấy khung hình từ CoreGraphics/IOSurface | Q |
| Hiển thị | Đưa khung hình vào thành phần kết xuất OpenGL | Q |
| Dừng | Giải phóng luồng và tài nguyên | Q |

---

## 5. Âm thanh

### 5.1. Đường phát và thu

| Đường | Công nghệ | Sự kiện | Mức |
|---|---|---|---|
| Thu micro | CoreAudio, AudioUnit | Cắm/rút, đổi thiết bị, tắt tiếng | Q |
| Phát loa | CoreAudio, AudioUnit | Cắm/rút, đổi thiết bị, tắt tiếng | Q |
| Theo dõi thiết bị | Thuộc tính CoreAudio | Thay đổi thiết bị mặc định, thêm/bớt thiết bị | Q |
| Đồng bộ mẫu | CoreMedia/CoreAudio | Đồng bộ âm thanh và hình ảnh | Q/S |

### 5.2. Xử lý tín hiệu

| Thành phần | Vai trò | Mức |
|---|---|---|
| Khử tiếng vọng | Giảm hồi tiếp loa-micro | Q |
| Tăng ích tự động | Ổn định mức thu | Q |
| Khử nhiễu | Giảm nền | Q |
| Lọc thông cao | Loại tần số thấp | Q |
| Phát hiện giọng nói | Hỗ trợ trộn và trạng thái nói | Q |
| Phát hiện tắt tiếng | Nhận biết micro bị tắt | Q |

### 5.3. Lỗi đặc thù

| Tình huống | Hành vi | Mức |
|---|---|---|
| Không có micro | Thông báo thiếu micro | Q |
| Không có loa | Thông báo thiếu loa | Q |
| Thiết bị bận | Không khởi tạo được; thông báo | Q |
| Mất kết nối thiết bị | Thông báo; dừng luồng tương ứng | Q |
| Đổi thiết bị mặc định | Cập nhật danh sách; có thể đổi luồng | Q |

---

## 6. Mã hóa và giải mã

| Thành phần | Vai trò | Phần cứng/phần mềm | Mức |
|---|---|---|---|
| H.264/AVC | Mã hóa/giải mã hình chính | VideoToolbox phần cứng; x264/OpenH264 phần mềm | Q |
| H.265/HEVC | Mã hóa/giải mã tùy chọn | VideoToolbox phần cứng; x265 phần mềm | Q |
| OpenH264 SVC | Nhóm SVC/simulcast | Phần mềm | Q |
| Opus | Âm thanh chính | Phần mềm | Q |
| G.711 PCMU/PCMA | Âm thanh tương thích | Phần mềm | Q |

| Thuộc tính VideoToolbox | Quan sát | Mức |
|---|---|---|
| Mã hóa H.264 phần cứng | Có | Q |
| Giải mã H.264 phần cứng | Có | Q |
| Mã hóa H.265 phần cứng | Có | Q |
| Giải mã H.265 phần cứng | Có | Q |
| Khởi tạo HEVC | Có thông báo thành công | Q |
| Dự phòng phần mềm | Có; chuyển khi phần cứng không hỗ trợ | Q |
| Sửa mốc thời gian H.264 | Có cấu hình riêng | Q |
| Kiểm tra hỗ trợ phần cứng | Có | Q |

---

## 7. Quyền và quyền riêng tư

### 7.1. Camera và micro

| Trạng thái | Ý nghĩa | Hành vi | Mức |
|---|---|---|---|
| Chưa xác định | Người dùng chưa chọn | Yêu cầu quyền khi cần | Q |
| Được phép | Đã cấp quyền | Tiếp tục thu/phát | Q |
| Bị từ chối | Người dùng từ chối | Hiển thị hộp thoại hướng dẫn | Q |
| Bị hạn chế | Chính sách hệ thống hạn chế | Hiển thị hộp thoại hướng dẫn | Q |

| Thành phần | Nội dung | Mức |
|---|---|---|
| Mô tả quyền camera | Giải thích mục đích hiển thị hình ảnh | Q |
| Mô tả quyền micro | Giải thích mục đích truyền tiếng nói | Q |
| Hộp thoại từ chối micro | Hướng dẫn mở phần quyền micro | Q |
| Hộp thoại từ chối camera | Hướng dẫn mở phần quyền camera | Q |
| Đường dẫn mở phần quyền | Liên kết hệ thống tới phần quyền riêng tư | Q |

### 7.2. Ghi màn hình

| Trạng thái | Ý nghĩa | Hành vi | Mức |
|---|---|---|---|
| Có quyền | Tạo được luồng hiển thị và thấy cửa sổ khác | Cho phép chọn nguồn | Q/S |
| Không có quyền | Không tạo được luồng hoặc không thấy cửa sổ | Hiển thị hướng dẫn cấp quyền | Q/S |
| Quyền thay đổi | Người dùng bật/tắt trong phần quyền | Kiểm tra lại trước khi chia sẻ | Q |

| Thành phần | Nội dung | Mức |
|---|---|---|
| Hộp thoại quyền ghi màn hình | Hướng dẫn mở phần ghi màn hình | Q |
| Mẹo bật lại | Hướng dẫn bỏ chọn rồi chọn lại | Q |
| Kiểm tra trên Big Sur | Có kiểm tra riêng khi khởi tạo/chia sẻ | Q |
| Sandbox | Không bật | Q |
| Quyền khai báo | Camera, micro, JIT, bộ nhớ thực thi không ký | Q |

---

## 8. Giao diện và tích hợp macOS

| Thành phần giao diện | Vai trò | Mức |
|---|---|---|
| Cửa sổ gọi âm thanh | Trạng thái, thời lượng, điều khiển micro/loa | Q |
| Cửa sổ gọi hình ảnh | Hiển thị hình, điều khiển camera, chia sẻ | Q |
| Cửa sổ thu nhỏ | Thu gọn cuộc gọi | Q |
| Cửa sổ người nhận | Cuộc gọi đến, chấp nhận/từ chối | Q |
| Cửa sổ nhóm | Lưới thành viên, trạng thái, quyền chủ phòng | Q |
| Bộ chọn chia sẻ | Chọn màn hình/cửa sổ | Q |
| Viền chia sẻ | Đánh dấu nguồn đang chia sẻ | Q |
| Thông báo thiếu thiết bị | Hướng dẫn kiểm tra micro/loa/camera | Q |
| Hộp thoại chọn loại cuộc gọi | Chuyển âm thanh/hình ảnh | Q |

| Tích hợp macOS | Hành vi | Mức |
|---|---|---|
| Agent không Dock | Ứng dụng chạy nền, không chiếm Dock | Q |
| Nổi trên cùng khi khởi tạo | Có dấu hiệu cấu hình cửa sổ nổi | S |
| Đa màn hình | Chọn màn hình để chia sẻ | Q |
| Toàn màn hình | Có chế độ mở rộng/thu nhỏ | Q |
| Độ phân giải cao | Có khai báo | Q |
| Chuyển đồ họa tự động | Có khai báo | Q |
| AppleScript | Có liên kết framework; chưa xác lập mục đích | ? |

---

## 9. Bảo mật và triển khai

| Hạng mục | Quan sát | Ghi chú |
|---|---|---|
| Hardened runtime | Bật | Duy trì khi ký phát hành |
| Sandbox | Không bật | Ứng dụng có quyền hệ thống rộng hơn |
| Quyền camera/micro | Có khai báo | Phù hợp chức năng gọi |
| Quyền JIT/bộ nhớ thực thi | Có khai báo | Cần kiểm soát nguồn nội dung thực thi |
| Team ID | CVB6BX97VM | Dùng để đối chiếu chữ ký |
| Ký hiệu C++ | Còn nhiều trong slice x86_64 | Cân nhắc loại bỏ khi phát hành |
| Thư viện phụ zocr_vision | Có trong gói | Cần xác minh nguồn gốc và chữ ký |
| Metadata Electron | Còn khóa ElectronAsarIntegrity | Nên loại bỏ metadata không dùng |
| Tệp cấu hình | INI trong thư mục nền | Kiểm soát quyền đọc/ghi |
| Nhật ký | Có nhật ký và số liệu | Kiểm soát quyền đọc và thời gian lưu |
| Số phiên bản | Không có trong Info.plist | Dùng mã băm/ngày dựng để quản lý |

---

## 10. Lỗi và phục hồi đặc thù Darwin

| Nhóm | Tình huống | Hành vi | Phục hồi |
|---|---|---|---|
| Quyền micro | Bị từ chối | Hộp thoại hướng dẫn | Mở phần quyền micro |
| Quyền camera | Bị từ chối | Hộp thoại hướng dẫn | Mở phần quyền camera |
| Quyền màn hình | Bị từ chối | Hộp thoại hướng dẫn | Mở phần ghi màn hình |
| Camera | Thiết bị bận | Không mở được | Đóng ứng dụng đang dùng |
| Camera | Mất kết nối | Thông báo; dừng luồng | Cắm lại; chọn thiết bị khác |
| Màn hình | Không tạo được luồng | Thông báo lỗi chia sẻ | Kiểm tra quyền; chọn nguồn khác |
| Màn hình | Mất nguồn | Dừng chia sẻ | Chọn lại nguồn |
| Kênh cục bộ | Thiếu kênh | Không gửi/nhận được | Khởi động lại tiến trình |
| Kênh cục bộ | Sai mã kênh | Từ chối kết nối | Kiểm tra tham số khởi động |
| Phần cứng video | Không hỗ trợ HEVC | Chuyển phần mềm | Dùng H.264 hoặc cập nhật hệ thống |
| Phần cứng video | Lỗi VideoToolbox | Chuyển phần mềm | Kiểm tra driver/hệ thống |

---

## 11. Đối chiếu với phần dùng chung

| Chủ đề | Tham chiếu |
|---|---|
| Kiến trúc và vai trò | `zalo-call-common.md`, mục 1 |
| Kênh cục bộ và thông điệp | mục 2 |
| Cấu hình phiên | mục 3 |
| Máy trạng thái một-một | mục 4 |
| Máy trạng thái nhóm | mục 5 |
| SRTP và chọn máy chủ | mục 6 |
| Bộ mã hóa và điều khiển thích ứng | mục 7 và 8 |
| Chia sẻ màn hình | mục 10 |
| Số liệu chẩn đoán | mục 11 |

---

## 12. Điểm chưa xác lập riêng cho Darwin

| Câu hỏi | Trạng thái |
|---|---|
| Vai trò của QtNetwork và QtWebSockets trong luồng chính | Chưa xác lập |
| Vai trò của thư viện zocr_vision | Chưa xác lập |
| Vai trò của AppleScriptKit/AppleScriptObjC | Chưa xác lập |
| Có dùng Metal cho kết xuất hay chỉ liên kết | Chưa xác lập |
| Cơ chế tạo đường dẫn kênh cục bộ | Chưa xác lập |
| Nguồn vật liệu khóa của tầng thông điệp cục bộ | Chưa xác lập |
| Hành vi khác biệt giữa slice arm64 và x86_64 | Chưa xác lập |
| Chính sách chọn camera/micro mặc định | Chưa xác lập |
| Mức độ đầy đủ của chữ ký cho thư viện phụ | Chưa xác lập |
| Quan hệ tiến trình chính xác với ứng dụng điều khiển | Chưa xác lập |

# ZaloCall — Hồ sơ kỹ thuật nền tảng Windows

Tài liệu này bổ sung cho `zalo-call-common.md`. Phần dùng chung mô tả kiến trúc, giao thức, máy trạng thái, mã hóa và điều khiển phương tiện. Tài liệu này chỉ mô tả các đặc điểm riêng của bản Windows.

---

## 0. Phạm vi và artifact

| Hạng mục | Giá trị | Mức |
|---|---|---|
| Tệp phân tích | ZaloCall.exe | Q |
| Kích thước | 19.595.816 byte | Q |
| Mã băm SHA-256 | 568280361ba89db28967b98dc7303a297364c0971ba2a0a9114e02287806e8e1 | Q |
| Định dạng | PE32, Intel i386, giao diện đồ họa | Q |
| Thời điểm header PE | 2026-10-29 14:18:44 UTC | Q |
| Thời điểm tệp | 2026-12-01 19:38:44 +07:00 | Q |
| Bộ liên kết | 14.16 | Q |
| Hệ con | Windows GUI, phiên bản hệ con 6.00 | Q |
| Tài nguyên phiên bản | Không có tài nguyên VERSIONINFO | Q |
| Bản kê khai | Yêu cầu mức thực thi asInvoker; không yêu cầu uiAccess | Q |
| Chữ ký Authenticode | Có; nhà phát hành VNG GROUP JSC; chuỗi tin cậy chưa xác minh | Q |
| Tệp ký hiệu gỡ lỗi đi kèm | Có trong thư mục con `pdbs` | Q |
| Mã nhận diện bản dựng | 9eb1dc56636b6e29f365bbfe312a441c2c1aae60 | Q |
| Tệp cùng thư mục | Zalo.exe và các thư viện Qt; chưa phân tích | Q |

---

## 1. Hồ sơ nhị phân

### 1.1. Bố cục tổng quát

| Thuộc tính | Giá trị | Mức |
|---|---|---|
| Kiểu tệp | PE32, Intel i386, giao diện đồ họa | Q |
| Kích thước mã | Khoảng 14,7 MiB | Q |
| Tài nguyên | Biểu tượng và bản kê khai; không có tài nguyên phiên bản | Q |
| Dời chỗ | Có thông tin dời chỗ | Q |

### 1.2. Thuộc tính bảo vệ

| Thuộc tính | Trạng thái | Cơ sở |
|---|---|---|
| Dời chỗ động | Bật | Cờ DllCharacteristics |
| NX tương thích | Bật | Cờ DllCharacteristics |
| Force integrity | Tắt | Cờ DllCharacteristics |
| No SEH | Tắt | Cờ DllCharacteristics |
| Control Flow Guard | Có dấu hiệu được trang bị | Cờ GuardFlags; chưa xác minh từng điểm kiểm tra |
| Bảo vệ ngăn xếp | Có dấu hiệu | Bảng cấu hình tải |
| Chữ ký Authenticode | Có hiện diện | Bảng chứng thư; chưa xác minh hiệu lực |

### 1.3. Chữ ký và bản dựng

| Thuộc tính | Giá trị |
|---|---|
| Chủ thể | VNG GROUP JSC; Việt Nam; Thành phố Hồ Chí Minh |
| Tổ chức | Private Organization |
| Nhà phát hành chuỗi | DigiCert Trusted G4 Code Signing RSA4096 SHA384 2021 CA1 |
| Hiệu lực chứng thư | 2026-03-04 đến 2026-12-09 |
| Thuật toán băm | SHA-256 |
| Thuật toán chữ ký | SHA-256 với RSA |
| Kết luận | Chữ ký hiện diện; tài liệu không xác minh chuỗi tin cậy hay toàn vẹn tuyệt đối |

### 1.4. Tài nguyên

| Loại tài nguyên | Nội dung | Ghi chú |
|---|---|---|
| Biểu tượng | Nhiều kích thước từ 16 đến 128 pixel | Có nhóm biểu tượng chính |
| Bản kê khai | Yêu cầu asInvoker | Không yêu cầu quyền quản trị |
| Phiên bản | Không có | Không có số phiên bản sản phẩm trong tài nguyên |
| Chuỗi giao diện/chẩn đoán | Có trong dữ liệu chỉ đọc | Không thuộc bảng tài nguyên PE |

---

## 2. Thành phần thực thi và phụ thuộc

### 2.1. Thư viện nhập chính

| Thư viện | Số mục nhập | Vai trò |
|---|---:|---|
| Qt5Widgets.dll | 771 | Giao diện cửa sổ, điều khiển |
| Qt5Gui.dll | 237 | Đồ họa, sự kiện giao diện |
| Qt5Core.dll | 227 | Hạ tầng chuỗi, thời gian, sự kiện |
| MSVCP140.dll | 189 | Thư viện chuẩn C++ |
| KERNEL32.dll | 142 | Tiến trình, tệp, đồng bộ, bộ nhớ |
| USER32.dll | 67 | Cửa sổ, thông điệp, bàn phím, chuột |
| CRT math | 53 | Phép toán học |
| Qt5Multimedia.dll | 50 | Âm thanh, phương tiện |
| WINMM.dll | 42 | Âm thanh dự phòng, bộ đếm thời gian |
| WS2_32.dll | 41 | Mạng TCP/UDP |
| Thư viện bảo mật/đăng ký | 13 | Bảo mật, đăng ký, dịch vụ |
| GDI32.dll | 14 | Đồ họa cửa sổ, chụp màn hình dự phòng |
| ole32.dll, OLEAUT32.dll | 9 và 5 | COM, điều khiển hệ thống |
| WININET.dll | 6 | Truy cập HTTP |
| bcrypt.dll | 3 | Sinh số ngẫu nhiên, băm |
| d3d11.dll, dxgi.dll và DWM | 1 mỗi thư viện | Đồ họa, chụp màn hình, hiệu ứng cửa sổ |
| Qt5WinExtras.dll | 1 | Tích hợp đặc thù Windows |

### 2.2. Thành phần tĩnh đáng chú ý

| Thành phần | Vai trò quan sát được | Mức |
|---|---|---|
| Bộ máy WebRTC | RTP/RTCP, SRTP, jitter, mã hóa/giải mã, ước lượng băng thông | Q |
| x264 | Mã hóa H.264 phần mềm | Q |
| x265 | Mã hóa H.265 phần mềm | Q |
| OpenH264 | Mã hóa/giải mã H.264, SVC, nội dung màn hình | Q |
| FFmpeg | Giải mã H.264/H.265; có đường giải mã phần cứng D3D11VA | Q |
| Crypto++ | Băm, mã hóa đối xứng, trao đổi khóa, chữ ký | Q |
| SRTP | Bảo vệ RTP/RTCP | Q |
| Qt5Multimedia | Âm thanh, phương tiện | Q |

### 2.3. Điểm khác biệt so với bản Darwin

| Điểm | Windows | Hệ quả |
|---|---|---|
| Mạng ứng dụng | Dùng WinInet và Winsock; không nhập QtNetwork | Tầng mạng do thành phần riêng đảm nhiệm |
| Cơ sở dữ liệu | Không nhập QtSql/SQLite | Không có dấu hiệu lưu trữ cục bộ kiểu cơ sở dữ liệu trong tiến trình này |
| Kênh cục bộ | Named pipe | Khác cơ chế AF_UNIX của Darwin |
| Đồ họa | D3D11, DXGI, GDI | Phù hợp chụp màn hình và hiển thị trên Windows |
| Âm thanh | Windows Audio Session/Core Audio và WinMM | Hai đường phát/thu |

---

## 3. Tiến trình và kênh cục bộ

### 3.1. Mô hình

| Thành phần | Vai trò | Mức |
|---|---|---|
| Tiến trình cuộc gọi | Chủ thể của tài liệu này; hiển thị giao diện và chạy phương tiện | Q |
| Ứng dụng điều khiển | Cấp cấu hình, danh tính phiên, lệnh gọi qua kênh cục bộ | S |
| Kênh gửi | Tiến trình cuộc gọi gửi thông điệp cho ứng dụng điều khiển | Q |
| Kênh nhận | Tiến trình cuộc gọi nhận lệnh/cấu hình | Q |
| Khóa đơn thực thể | Ngăn nhiều thực thể không mong muốn | S |
| Cửa sổ ẩn | Điểm nhận thông điệp hệ thống và kích hoạt | S |

### 3.2. Trình tự kênh cục bộ

| Bước | Hành vi | Mức |
|---|---|---|
| 1 | Mở kênh gửi và kênh nhận theo mã kênh ba phần | Q |
| 2 | Gửi thông điệp báo sẵn sàng | Q |
| 3 | Nhận cấu hình khởi tạo, ngôn ngữ, thiết bị, tùy chọn nâng cao | Q |
| 4 | Nhận lệnh gọi và chuyển sang máy trạng thái cuộc gọi | Q |
| 5 | Gửi cập nhật trạng thái, danh sách thiết bị, kết quả gọi | Q |
| 6 | Nhận lệnh ẩn, hiện, kết thúc hoặc thoát | Q |

### 3.3. Đặc tính kênh

| Thuộc tính | Giá trị | Mức |
|---|---|---|
| Công nghệ | Named pipe | Q |
| Số kênh logic | Hai: gửi và nhận | Q |
| Định danh | Ba phần, phân tách bằng dấu chấm phẩy | Q/S |
| Bảo vệ nội dung | AES-128-CBC, biểu diễn thập lục phân | Q/S |
| Xác nhận | Có xác nhận mức ứng dụng | Q/S |
| Lỗi thiếu kênh | “no send pipe”, “no recv pipe” | Q |
| Lỗi mã kênh | “wrong ipcId” | Q |
| Lỗi dữ liệu | “Invalid json data”; gói không hợp lệ bị bỏ qua | Q |

### 3.4. Đơn thực thể và kích hoạt

| Cơ chế | Quan sát | Mức |
|---|---|---|
| Khóa đơn thực thể | Có tên khóa và cơ chế chờ/giải phóng | Q |
| Cửa sổ nhận thông điệp | Có cơ chế tạo/định vị cửa sổ và đăng ký thông điệp | S |
| Hành vi | Thực thể thứ hai không mở thêm giao diện; chuyển tiếp kích hoạt | S |

---

## 4. Thu nhận hình ảnh

### 4.1. Camera

| Thuộc tính | Giá trị | Mức |
|---|---|---|
| Công nghệ | DirectShow | Q |
| Liệt kê thiết bị | Có bộ liệt kê thiết bị DirectShow | Q |
| Cấu hình định dạng | Có giao diện cấu hình luồng | Q |
| Trạng thái bận | Có thông báo không kết nối được thiết bị | Q |
| Đổi độ phân giải | Có yêu cầu khởi động lại thiết bị | Q |
| Lỗi đồ thị | Không thêm được thiết bị vào đồ thị; không kết nối được đầu ra | Q |
| Lỗi định dạng | Không đặt được định dạng đầu ra | Q |

### 4.2. Màn hình

| Nguồn | Cơ chế ưu tiên | Cơ chế dự phòng | Ràng buộc | Mức |
|---|---|---|---|---|
| Toàn bộ màn hình | DXGI Desktop Duplication | GDI | DirectX 11; phiên 0 không hỗ trợ; định dạng RGBA | Q |
| Cửa sổ | DXGI/GDI kết hợp | Magnifier | Cửa sổ phải còn tồn tại; có thể lỗi khi cửa sổ đóng | Q |
| Ứng dụng | Liệt kê cửa sổ theo tiến trình | GDI | Cần quyền truy cập cửa sổ | Q/S |
| Vùng màn hình | Cắt từ khung màn hình | GDI | Phụ thuộc khung nguồn | S |

### 4.3. Đường ống chụp màn hình

| Giai đoạn | Hành vi | Mức |
|---|---|---|
| Liệt kê nguồn | Liệt kê màn hình, cửa sổ, ứng dụng | Q |
| Chọn nguồn | Người dùng chọn trong giao diện | Q |
| Khởi tạo | Tạo bộ chụp theo nguồn | Q |
| Chụp | Lấy khung từ DXGI/GDI/Magnifier | Q |
| Chuyển đổi | Chuyển khung sang định dạng đầu vào bộ mã hóa | Q |
| Hiển thị viền | Vẽ viền/khung quanh nguồn đang chia sẻ | Q |
| Dừng | Giải phóng nguồn và cửa sổ viền | Q |

### 4.4. Lỗi đặc thù

| Tình huống | Thông báo/hành vi | Mức |
|---|---|---|
| Không có DirectX 11 | Không khởi tạo được thành phần DXGI; chuyển sang GDI | Q |
| Chạy ở phiên 0 | DXGI không khả dụng | Q |
| Định dạng khung không phải RGBA | Từ chối khung; có thể chuyển đổi | Q |
| Cửa sổ đóng khi liệt kê | Thử lại; hết lượt thử dẫn đến báo lỗi | Q |
| Không chụp được khung | Thử lại; chuyển bộ chụp dự phòng | Q |
| Mất nguồn chia sẻ | Dừng chia sẻ; thông báo | Q |

---

## 5. Âm thanh

### 5.1. Đường phát và thu

| Đường | Công nghệ | Dự phòng | Mức |
|---|---|---|---|
| Thu micro | Windows Audio Session/Core Audio | WinMM | Q |
| Phát loa | Windows Audio Session/Core Audio | WinMM | Q |
| Đồng bộ luồng thu | MMCSS | Không quan sát | Q |
| Liệt kê thiết bị | Bộ liệt kê thiết bị hệ thống | WinMM | Q |
| Theo dõi cắm/rút | Thông báo thiết bị | Có cơ chế làm mới | Q |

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
| Thiết bị thu bận | Không khởi tạo được; thông báo | Q |
| Thiết bị phát bận | Không khởi tạo được; thông báo | Q |
| Lỗi đọc bộ đệm thu | Ghi nhật ký; thử lại theo chu kỳ | Q |
| Không có thiết bị | Hiển thị thông báo thiếu micro/loa | Q |

---

## 6. Mã hóa và giải mã

| Thành phần | Vai trò | Phần cứng/phần mềm | Mức |
|---|---|---|---|
| H.264 | Mã hóa/giải mã hình chính | Phần mềm x264/OpenH264; giải mã phần cứng D3D11VA khi khả dụng | Q |
| H.265/HEVC | Mã hóa/giải mã tùy chọn | Phần mềm x265; giải mã phần cứng khi khả dụng | Q |
| OpenH264 SVC | Nhóm kiểu SVC/simulcast | Phần mềm | Q |
| Opus | Âm thanh chính | Phần mềm | Q |
| G.711 PCMU/PCMA | Âm thanh tương thích | Phần mềm | Q |

| Tham số | Ý nghĩa | Mức |
|---|---|---|
| Hồ sơ H.264 | Chọn hồ sơ/level | Q |
| Preset/tune x264 | Cân bằng tốc độ/chất lượng | Q |
| Preset/tune x265 | Cân bằng tốc độ/chất lượng | Q |
| Chế độ nội dung màn hình | Tối ưu cho văn bản/đường nét | Q |
| Chu kỳ khóa hình | Tần suất khóa hình | Q |
| Số luồng mã hóa | Mức song song | Q |

---

## 7. Giao diện và tích hợp hệ điều hành

| Thành phần giao diện | Vai trò | Mức |
|---|---|---|
| Cửa sổ gọi âm thanh | Hiển thị trạng thái, thời lượng, điều khiển micro/loa | Q |
| Cửa sổ gọi hình ảnh | Hiển thị hình, điều khiển camera, chia sẻ | Q |
| Cửa sổ thu nhỏ | Thu gọn cuộc gọi | Q |
| Cửa sổ người nhận | Hiển thị cuộc gọi đến, chấp nhận/từ chối | Q |
| Cửa sổ nhóm | Lưới thành viên, trạng thái, quyền chủ phòng | Q |
| Bộ chọn chia sẻ | Chọn màn hình/cửa sổ/ứng dụng | Q |
| Viền chia sẻ | Đánh dấu nguồn đang chia sẻ | Q |
| Thông báo thiếu thiết bị | Hướng dẫn kiểm tra micro/loa/camera | Q |
| Hộp thoại chọn loại cuộc gọi | Chuyển âm thanh/hình ảnh | Q |

| Tích hợp hệ điều hành | Hành vi | Mức |
|---|---|---|
| Cửa sổ ẩn | Nhận thông điệp hệ thống | S |
| Ẩn/hiện cửa sổ | Theo lệnh điều khiển | Q |
| Toàn màn hình | Có chế độ mở rộng/thu nhỏ | Q |
| Nhiều màn hình | Liệt kê và chọn màn hình | Q |
| Hiệu ứng cửa sổ | Dùng DWM để lấy thông tin/viền | Q |
| Khay hệ thống | Không xác lập | ? |

---

## 8. Bảo mật và triển khai

| Hạng mục | Quan sát | Khuyến nghị/ghi chú |
|---|---|---|
| Chữ ký tệp thực thi | Có Authenticode; VNG GROUP JSC | Xác minh chuỗi tin cậy khi triển khai |
| DLL đi kèm | Qt, CRT, OpenSSL, đồ họa | Kiểm soát đường dẫn tải thư viện |
| Quyền thực thi | asInvoker | Không yêu cầu quyền quản trị |
| CFG/ASLR/NX | Có dấu hiệu | Duy trì khi đóng gói |
| Tệp ký hiệu gỡ lỗi | Có PDB và mã bản dựng trong gói phát hành | Loại bỏ khỏi bản phát hành công khai |
| Số phiên bản | Không có tài nguyên phiên bản | Dùng mã bản dựng/đối chiếu tệp để quản lý phiên bản |
| Phiên 0 | Không hỗ trợ chụp DXGI | Không chạy trong phiên dịch vụ |
| Phụ thuộc đồ họa | DirectX 11 cho chụp màn hình | Kiểm tra driver trước khi triển khai |
| Tệp cấu hình | INI trong thư mục nền | Giới hạn quyền ghi/đọc theo người dùng |
| Nhật ký | Có nhật ký và số liệu | Kiểm soát quyền đọc và thời gian lưu |

Ghi chú: bản Windows có dấu hiệu để lộ danh tính nội bộ qua tệp ký hiệu gỡ lỗi. Đây là vấn đề đóng gói, không phải hành vi của ứng dụng.

---

## 9. Lỗi và phục hồi đặc thù Windows

| Nhóm | Tình huống | Hành vi | Phục hồi |
|---|---|---|---|
| Đồ họa | Không có DirectX 11 | Chuyển bộ chụp dự phòng | Cập nhật driver; dùng GDI |
| Phiên | Chạy ở phiên 0 | DXGI không khả dụng | Chạy trong phiên người dùng |
| Camera | Thiết bị bận | Không mở được; thông báo | Đóng ứng dụng đang dùng; chọn thiết bị khác |
| Camera | Đổi định dạng | Cần khởi động lại thiết bị | Chấp nhận khởi động lại |
| Màn hình | Cửa sổ đóng khi liệt kê | Thử lại có giới hạn | Làm mới danh sách |
| Màn hình | Mất khung | Thử lại; đổi bộ chụp | Chọn nguồn khác |
| Âm thanh | Lỗi bộ đệm | Ghi nhật ký; thử lại | Đổi thiết bị; khởi động lại |
| Kênh cục bộ | Thiếu kênh | Không gửi/nhận được | Khởi động lại tiến trình |
| Kênh cục bộ | Sai mã kênh | Từ chối kết nối | Kiểm tra tham số khởi động |
| Mạng | Đổi mạng | Đặt lại kênh | Chờ phục hồi; chọn lại máy chủ |

---

## 10. Đối chiếu với phần dùng chung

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

## 11. Điểm chưa xác lập riêng cho Windows

| Câu hỏi | Trạng thái |
|---|---|
| Tên chính xác của khóa đơn thực thể và cửa sổ nhận thông điệp | Chưa xác lập |
| Quan hệ tiến trình chính xác giữa ZaloCall.exe và Zalo.exe | Chưa xác lập |
| Việc dùng Media Foundation cho mã hóa/giải mã | Chưa xác lập |
| Việc dùng trình mã hóa phần cứng theo nhà sản xuất GPU | Chưa xác lập |
| Giá trị mặc định của thang chất lượng hình | Chưa xác lập |
| Chính sách chọn thiết bị mặc định khi có nhiều thiết bị | Chưa xác lập |
| Việc dùng khay hệ thống | Chưa xác lập |
| Mức độ đầy đủ của chữ ký cho các DLL đi kèm | Chưa xác lập |

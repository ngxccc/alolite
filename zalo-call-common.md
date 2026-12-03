# ZaloCall — Hồ sơ kỹ thuật hành vi dùng chung

Phiên bản tài liệu: 1.0  
Phạm vi áp dụng: ZaloCall cho Windows và ZaloCall cho macOS  
Cách đọc: tài liệu này mô tả **hợp đồng hành vi** và **giao thức quan sát được**, đủ để vận hành, kiểm thử và đối chiếu; tài liệu không đủ để tái tạo chi tiết triển khai. Tài liệu không đi vào địa chỉ bộ nhớ hay cấu trúc bộ nhớ. Các kết luận được diễn đạt bằng bảng, điều kiện, đại lượng và luật chuyển trạng thái.

---

## 0. Quy ước

### 0.1. Mức độ chắc chắn

| Nhãn | Ý nghĩa |
|---|---|
| Q | Quan sát trực tiếp từ metadata, chuỗi, thư viện liên kết, tài nguyên hoặc cấu trúc tệp của artifact |
| S | Suy luận hành vi từ nhiều quan sát độc lập; không phải quan sát thời gian chạy |
| ? | Chưa xác lập trong phạm vi phân tích; không dùng để kết luận là không tồn tại |

### 0.2. Quy ước ký hiệu

| Ký hiệu | Ý nghĩa |
|---|---|
| P | Nội dung thông điệp trước khi bảo vệ |
| C | Nội dung thông điệp sau khi bảo vệ |
| K, IV | Khóa và véc-tơ khởi tạo của tầng thông điệp cục bộ |
| B_est | Ước lượng băng thông khả dụng tại thời điểm quan sát |
| B_min, B_max | Giới hạn băng thông của cấu hình hoặc chính sách phiên |
| RTT | Thời gian khứ hồi |
| L | Tỷ lệ mất gói |
| J | Độ dao động trễ |
| S | Tập máy chủ ứng viên |
| F | Tập máy chủ khả dụng sau khi lọc |
| T_select | Ngưỡng thời gian chọn máy chủ |
| N_max | Số lần chuyển máy chủ tối đa |

### 0.3. Phạm vi

Tài liệu mô tả hai artifact:

| Hạng mục | Windows | Darwin |
|---|---|---|
| Tên hiển thị | ZaloCall.exe | ZaloCall |
| Định dạng | PE32, Intel i386 | Mach-O universal, x86_64 + arm64 |
| Kích thước | 19.595.816 byte | 37.114.976 byte tệp thực thi; 19.959.728 byte slice x86_64; 17.126.496 byte slice arm64 |
| Mã băm SHA-256 | 568280361ba89db28967b98dc7303a297364c0971ba2a0a9114e02287806e8e1 | dd0990088cd060c8b3b01f4c8d3122e0c732de946c834b0a2b16feb3d2d10e6c |
| Thời điểm ghi nhận | Tệp: 2026-12-01; header PE: 2026-10-29 14:18:44 UTC | Tệp: 2026-11-18 18:32:38 +07:00 |
| Kiến trúc phân tích chính | x86 32-bit | x86_64; arm64 có mặt trong bundle nhưng không phân tích độc lập trong tài liệu này |

Giới hạn chung:

| Giới hạn | Hệ quả |
|---|---|
| Phân tích tĩnh, không chạy ứng dụng | Không xác lập được hành vi thời gian chạy, giá trị mặc định thực tế, phản ứng với mạng thật |
| Không thu thập lưu lượng mạng | Không xác lập được nội dung tín hiệu thực tế, chứng chỉ máy chủ, hay ánh xạ tuyệt đối giữa thông điệp và máy chủ |
| Không có tài liệu thiết kế gốc | Tên gọi thành phần trong tài liệu là tên chức năng do người phân tích đặt, không phải tên nội bộ |
| Một số chuỗi xuất hiện ở cả hai nền tảng | Sự có mặt của chuỗi không chứng minh nhánh nền tảng đó sử dụng chuỗi ấy |
| Slice arm64 chưa phân tích độc lập | Kết luận cho Darwin chủ yếu dựa trên slice x86_64; khác biệt hành vi giữa hai kiến trúc chưa xác lập |

---

## 1. Kiến trúc hệ thống

### 1.1. Các bên tham gia

| Thành phần | Vai trò | Đầu vào | Đầu ra | Mức |
|---|---|---|---|---|
| Ứng dụng điều khiển | Cấp danh tính phiên, thông tin người dùng, danh bạ, lệnh gọi; quyết định khi nào mở tiến trình cuộc gọi | Phiên đăng nhập, hành động người dùng | Lệnh và cấu hình qua kênh cục bộ | S |
| Tiến trình cuộc gọi | Hiển thị giao diện cuộc gọi; điều phối thiết bị; thiết lập và duy trì phương tiện | Cấu hình, lệnh, sự kiện thiết bị, gói mạng | Trạng thái cuộc gọi, âm thanh, hình ảnh, số liệu chất lượng | Q |
| Dịch vụ tín hiệu/điều khiển | Trao đổi thông tin gọi giữa các bên; cấp máy chủ phương tiện và mã phiên | Yêu cầu gọi, trả lời, sự kiện nhóm | Kết quả gọi, danh sách máy chủ, mã phiên | S |
| Máy chủ phương tiện | Chuyển tiếp hoặc phân phối luồng thời gian thực | Luồng RTP/RTCP đã bảo vệ | Luồng RTP/RTCP cho các bên | S |
| Đối tác | Đầu cuối còn lại của cuộc gọi hoặc thành viên nhóm | Luồng phương tiện, tín hiệu | Luồng phương tiện, trạng thái | S |
| Nền tảng hệ điều hành | Cung cấp thiết bị, quyền, đồng hồ, mạng, kết xuất hình ảnh | Yêu cầu từ tiến trình cuộc gọi | Thiết bị, khung hình, âm thanh, sự kiện | Q |

### 1.2. Mô hình triển khai cuộc gọi

| Chế độ | Mô hình truyền phương tiện | Đặc điểm quan sát được | Mức |
|---|---|---|---|
| Một-một | Ngang hàng trực tiếp hoặc qua máy chủ chuyển tiếp | Có địa chỉ RTP/RTCP riêng, có địa chỉ đối tác, có chế độ chuyển tiếp | Q/S |
| Nhóm kiểu SFU simulcast | Máy chủ phân phối luồng; mỗi bên gửi nhiều mức chất lượng | Có cấu hình simulcast, có yêu cầu khóa hình, có chất lượng theo từng thành viên | Q/S |
| Nhóm kiểu SVC | Máy chủ phân phối luồng; bộ mã hóa phân tầng không gian/thời gian | Có cấu hình SVC, có bộ mã hóa phần mềm hỗ trợ | Q/S |
| Nhóm kiểu MCU | Máy chủ trộn luồng | Tên chế độ xuất hiện trong artifact; chưa quan sát thấy lựa chọn thời gian chạy | ? |
| Chia sẻ màn hình | Luồng phương tiện riêng | Trong nhóm chỉ một người chia sẻ tại một thời điểm | Q |

### 1.3. Ranh giới tin cậy

| Ranh giới | Nội dung đi qua | Biện pháp bảo vệ quan sát được | Mức |
|---|---|---|---|
| Ứng dụng điều khiển ↔ tiến trình cuộc gọi | Danh tính phiên, cấu hình, lệnh gọi, trạng thái, danh sách thiết bị | Kênh cục bộ; thông điệp được mã hóa và có xác nhận | Q |
| Tiến trình cuộc gọi ↔ dịch vụ tín hiệu | Yêu cầu/trả lời gọi, máy chủ phương tiện, mã phiên | Không thuộc phạm vi artifact; không kết luận | ? |
| Các bên ↔ máy chủ phương tiện | RTP/RTCP | SRTP/SRTCP; hồ sơ mã hóa quan sát được | Q/S |
| Tiến trình cuộc gọi ↔ hệ điều hành | Thiết bị, quyền, tệp cấu hình, nhật ký | Quyền của hệ điều hành; chữ ký và quyền của ứng dụng | Q/S |

Ghi chú: tài liệu không kết luận toàn bộ cuộc gọi là mã hóa đầu-cuối. Với mô hình SFU, máy chủ có thể là điểm kết thúc hoặc điểm chuyển tiếp phương tiện; mức bảo vệ thực tế phụ thuộc thiết kế hệ thống.

---

## 2. Vòng đời tiến trình và kênh cục bộ

### 2.1. Trình tự khởi động

| Bước | Sự kiện | Đầu vào | Đầu ra | Mức |
|---|---|---|---|---|
| 1 | Ứng dụng điều khiển tạo tiến trình cuộc gọi | Đường dẫn thực thi; tham số phiên; mã kênh cục bộ | Tiến trình cuộc gọi bắt đầu | S |
| 2 | Tiến trình cuộc gọi mở hai kênh | Mã kênh gồm ba phần | Kênh gửi và kênh nhận sẵn sàng | Q/S |
| 3 | Tiến trình cuộc gọi báo sẵn sàng | Kênh đã mở | Thông điệp cập nhật “native-ready” | Q |
| 4 | Ứng dụng điều khiển gửi cấu hình khởi tạo | Thông tin người dùng, phiên, thư mục nền, tùy chọn, thiết bị | Tiến trình cuộc gọi nạp cấu hình và tạo giao diện | Q/S |
| 5 | Tiến trình cuộc gọi nhận lệnh gọi | Lệnh gọi, thông tin đối tác, mã cuộc gọi, loại cuộc gọi | Cửa sổ cuộc gọi xuất hiện; máy trạng thái chuyển bước | Q |
| 6 | Kết thúc | Lệnh kết thúc hoặc sự kiện mạng | Thiết bị dừng; trạng thái kết thúc; cửa sổ đóng | Q/S |

### 2.2. Mã kênh cục bộ

| Thuộc tính | Giá trị quan sát được | Mức |
|---|---|---|
| Số phần | Ba phần, phân tách bằng dấu chấm phẩy | Q/S |
| Ý nghĩa ba phần | Hai tên kênh truyền dữ liệu; phần còn lại thuộc cơ chế định danh/kết nối | S |
| Windows | Kênh dạng named pipe; có máy chủ và máy khách trong cùng tiến trình | Q/S |
| Darwin | Kênh AF_UNIX dạng luồng; mỗi chiều có một tên riêng | Q |
| Kiểm tra hợp lệ | Số phần khác ba bị từ chối | Q |
| Lỗi kênh | “Ipc not ready”, “no send pipe”, “no recv pipe” | Q |

### 2.3. Khuôn dạng thông điệp

Thông điệp là văn bản có cấu trúc, gồm các khóa quan sát được:

| Khóa | Kiểu dữ liệu | Vai trò | Mức |
|---|---|---|---|
| type | chuỗi | Loại thông điệp: update, response, sendSignal | Q |
| command | chuỗi hoặc số | Tên hành động hoặc mã tín hiệu | Q |
| data | cấu trúc hoặc chuỗi | Nội dung theo từng hành động | Q |
| params | cấu trúc | Nội dung nhóm trong một số thông điệp | Q |
| state | chuỗi | Trạng thái rút gọn: free hoặc incall | Q |
| callState | số hoặc chuỗi | Trạng thái cuộc gọi chi tiết | Q/S |
| callType | số | Loại cuộc gọi: một-một, nhóm simulcast, nhóm SVC, MCU | Q/S |
| session | chuỗi | Định danh phiên | Q |
| reason | số hoặc chuỗi | Lý do kết thúc hoặc lý do thay đổi | Q |
| code | số | Mã kết quả hoặc mã lỗi | Q |
| result | cấu trúc/chuỗi | Kết quả trả về | Q |

Các dạng thông điệp quan sát được:

| Dạng | type | command | data | Mức |
|---|---|---|---|---|
| Báo sẵn sàng | update | native-ready | rỗng | Q |
| Cập nhật trạng thái gọi | update | callState | state = free hoặc incall | Q |
| Phản hồi hiển thị | response | show | error, extendData | Q |
| Tín hiệu kết thúc | sendSignal | mã tín hiệu kết thúc | toId, callId | Q |
| Tín hiệu chia sẻ màn hình | sendSignal | mã tín hiệu chia sẻ | shareScreenId, hostCall, callId, status, userId, audioState, videoState, data | Q |
| Cập nhật cấu hình | update | command cấu hình | cấu hình phương tiện/mạng | Q/S |
| Cập nhật thiết bị | update | danh sách thiết bị | danh sách thiết bị | Q/S |
| Cập nhật ngôn ngữ | update | ngôn ngữ | mã ngôn ngữ | Q |
| Cập nhật thông tin cục bộ | update | thông tin cục bộ | hồ sơ người dùng cục bộ | Q/S |

### 2.4. Bảo vệ thông điệp cục bộ

| Thuộc tính | Giá trị | Mức |
|---|---|---|
| Phép xử lý | AES-128-CBC | Q |
| Độ dài khóa | 16 byte | Q |
| Độ dài véc-tơ khởi tạo | 16 byte | Q |
| Độ dài vật liệu khóa | 32 byte, gồm khóa và véc-tơ khởi tạo | Q |
| Đệm | Đệm theo khối, loại bỏ phần đệm khi giải mã | Q/S |
| Biểu diễn trên kênh | Chuỗi thập lục phân của bản mã | Q |
| Ràng buộc độ dài bản mã | Bội số của 16 byte | Q |
| Xác nhận | Bên nhận gửi lại xác nhận mức ứng dụng sau khi xử lý | Q |
| Nguồn vật liệu khóa | Chưa xác lập; có dấu hiệu được cấp từ cấu hình khởi tạo | ? |
| Cách tạo véc-tơ khởi tạo | Chưa xác lập | ? |
| Bảo vệ phát lại | Chưa xác lập | ? |

Cơ sở của bảng trên: phép mã hóa, độ dài khóa, độ dài véc-tơ khởi tạo và xác nhận được xác lập trực tiếp trên slice Darwin. Bản Windows có cùng mô-đun thông điệp, cùng chuỗi mã hóa và cùng mô-đun trao đổi thông điệp; tài liệu chưa giải mã độc lập tầng này trên Windows, nên các dòng tương ứng của Windows được xem là cùng họ giao thức.

Biểu diễn toán học:

C = AES-128-CBC(K, IV, Pad(P))

P = Unpad(AES-128-CBC⁻¹(K, IV, C))

Điều kiện hợp lệ:

| Điều kiện | Hệ quả |
|---|---|
| Độ dài C chia hết cho 16 | Được xử lý tiếp |
| Độ dài C không chia hết cho 16 | Bị từ chối |
| Chuỗi đầu vào không phải thập lục phân hợp lệ | Bị từ chối |
| Thông điệp không phân tích được | Bị bỏ qua và ghi nhật ký |

### 2.5. Lệnh điều khiển quan sát được

| Lệnh | Hướng | Đầu vào chính | Đầu ra chính | Mức |
|---|---|---|---|---|
| init | điều khiển → cuộc gọi | Thư mục nền, thông tin người dùng, phiên, tùy chọn nâng cao, thiết bị | Cấu hình được nạp; giao diện sẵn sàng | Q |
| updateLang | điều khiển → cuộc gọi | Mã ngôn ngữ | Chuỗi giao diện được cập nhật | Q |
| listDevice | điều khiển → cuộc gọi | Danh sách thiết bị | Danh sách thiết bị được làm mới | Q |
| advancedOptions | điều khiển → cuộc gọi | Tùy chọn nâng cao | Cấu hình vận hành được cập nhật | Q |
| updateLocal | điều khiển → cuộc gọi | Hồ sơ cục bộ | Giao diện người dùng cục bộ được làm mới | Q |
| makeCall | điều khiển → cuộc gọi | Đối tác, mã cuộc gọi, loại cuộc gọi, phiên | Cuộc gọi được khởi tạo | Q |
| endCall | điều khiển → cuộc gọi | Mã cuộc gọi, lý do | Cuộc gọi kết thúc | Q |
| getListDevice | điều khiển → cuộc gọi | Yêu cầu danh sách | Danh sách thiết bị trả về | Q |
| checkDevice | điều khiển → cuộc gọi | Yêu cầu kiểm tra | Kết quả kiểm tra thiết bị | Q |
| hide | điều khiển → cuộc gọi | Không có | Cửa sổ cuộc gọi ẩn | Q |
| exit | điều khiển → cuộc gọi | Không có | Tiến trình kết thúc | Q |
| show | cuộc gọi → điều khiển | error, extendData | Yêu cầu hiển thị/ẩn giao diện | Q |
| updateCallState | cuộc gọi → điều khiển | state = free hoặc incall | Đồng bộ trạng thái | Q |
| updateListDevice | cuộc gọi → điều khiển | Danh sách thiết bị | Đồng bộ danh sách | Q |
| ringRingCall | cuộc gọi → điều khiển | Thông tin đối tác, mã cuộc gọi | Yêu cầu đổ chuông/đánh thức | Q |
| endCall | cuộc gọi → điều khiển | Bên nhận, mã cuộc gọi | Yêu cầu kết thúc | Q |
| responseMakeCall | cuộc gọi → điều khiển | error, extendData | Kết quả xử lý yêu cầu gọi | Q |
| responseEndCall | cuộc gọi → điều khiển | Kết quả | Xác nhận kết thúc | Q |
| responseListDevice | cuộc gọi → điều khiển | Danh sách thiết bị | Trả lời yêu cầu danh sách | Q |
| nhóm tín hiệu gọi nhóm | hai chiều | hostCall, groupId, partnerInfo, failedId, noise, interval | Đồng bộ phòng và thành viên | Q |
| chia sẻ màn hình | hai chiều | shareScreenId, hostCall, callId, status, userId, audioState, videoState | Bật/tắt chia sẻ | Q |

### 2.6. Hợp đồng đầu vào/đầu ra

| Chức năng | Đầu vào | Điều kiện | Đầu ra | Lỗi |
|---|---|---|---|---|
| Khởi động | Mã kênh ba phần; cấu hình khởi tạo | Kênh mở được; cấu hình hợp lệ | Thông điệp sẵn sàng; giao diện được tạo | Thiếu kênh; sai mã kênh; cấu hình không hợp lệ |
| Gọi một-một | Đối tác; mã cuộc gọi; phiên; loại cuộc gọi | Phiên hợp lệ; có máy chủ khả dụng | Chuỗi trạng thái gọi; luồng phương tiện | Không có máy chủ; thiết bị lỗi; đối tác từ chối |
| Nhận cuộc gọi | Tín hiệu đến; thông tin bộ mã hóa; máy chủ chuyển tiếp | Quyền thiết bị hợp lệ | Giao diện đến; chấp nhận/từ chối | Quyền bị từ chối; thiết bị thiếu |
| Kết thúc | Lệnh kết thúc hoặc sự kiện mạng | Cuộc gọi đang hoạt động | Trạng thái kết thúc; thiết bị dừng | Kênh lỗi; thiết bị không dừng |
| Cập nhật thiết bị | Danh sách thiết bị mới | Danh sách hợp lệ | Danh sách hiển thị được làm mới | Thiết bị bận; thiết bị rời hệ thống |
| Chia sẻ màn hình | Nguồn chia sẻ; quyền ghi màn hình | Có quyền; nguồn còn tồn tại | Luồng chia sẻ; trạng thái chia sẻ | Mất quyền; mất nguồn; đã có người chia sẻ |
| Gọi nhóm | Nhóm; danh sách mời; hostCall | Có quyền; phòng còn chỗ | Trạng thái phòng; danh sách thành viên | Phòng đầy; không tương thích; bị chặn |
| Chẩn đoán | Số liệu mạng/phương tiện | Phiên đang hoạt động | Bản ghi số liệu; nhật ký | Không ghi được tệp; thiếu số liệu |

---

## 3. Cấu hình phiên

### 3.1. Cấu hình cuộc gọi

| Khóa | Kiểu | Ý nghĩa | Mức |
|---|---|---|---|
| caller | 0 hoặc 1 | Vai trò gọi: bên gọi hoặc bên nhận | Q |
| userId | số | Định danh người dùng cục bộ | Q |
| partnerId | số | Định danh đối tác | Q |
| callId | số | Định danh cuộc gọi | Q |
| sessionId | chuỗi | Định danh phiên | Q |
| protocol | số | Chọn giao thức/kênh truyền | Q |
| videoCall | 0 hoặc 1 | Cuộc gọi âm thanh hoặc có hình ảnh | Q |
| statFilename | chuỗi | Tệp số liệu/chẩn đoán | Q |
| extraInfo | chuỗi có cấu trúc | Thông tin bổ sung của phiên | Q |
| roomId | chuỗi/số | Phòng nhóm | Q |
| hostCall | số | Định danh phiên nhóm do máy chủ cấp | Q |
| groupId | chuỗi/số | Định danh nhóm | Q |

### 3.2. Thông tin khởi tạo

| Thành phần | Vai trò | Mức |
|---|---|---|
| Thư mục nền | Nơi đặt tệp cấu hình và nhật ký của tiến trình cuộc gọi | Q |
| Thông tin người dùng cục bộ | Tên, ảnh, mã người dùng, trạng thái hiển thị | Q/S |
| Thông tin phiên | Danh tính phiên và tham số do ứng dụng điều khiển cấp | Q |
| Tùy chọn nâng cao | Cấu hình vận hành và thử nghiệm | Q |
| Danh sách thiết bị | Camera, micro, loa và thiết bị màn hình | Q/S |
| Ngôn ngữ | Mã ngôn ngữ cho giao diện | Q |
| Cờ quyền | Trạng thái quyền truy cập thiết bị trên nền tảng | Q/S |
| Định danh cửa sổ | Liên kết cửa sổ với ứng dụng điều khiển trên Windows | Q |

### 3.3. Tệp cấu hình

Đường dẫn quan sát được:

| Nền tảng | Đường dẫn | Mức |
|---|---|---|
| Windows | Thư mục nền + “\zalocall_config.ini” | Q/S |
| Darwin | Thư mục nền + “/zalocall_config.ini” | Q |

Định dạng: tệp INI đọc qua cơ chế cấu hình của bộ giao diện Qt. Các nhóm khóa tiêu biểu:

| Nhóm | Khóa tiêu biểu | Ý nghĩa |
|---|---|---|
| Mạng và máy chủ | supportIPv4, preferIPv6, supportTCP, tcpServers, forceTCP, fallbackServers, selectedServerNum, maxSwitchServer, timeWaitSelectServer, timeWaitInitServer, thresholdSwitch, thresholdBadSwitch, selectServer2Side, zone, cacheType | Chọn họ địa chỉ, giao thức, máy chủ dự phòng, ngưỡng chuyển máy chủ |
| Kênh và ổn định | retryNwEnable, retryNwQueue, retryNwTimeMs, socketReset, socketResetTimer, socketPendingBuffer, socketMaxPendingTime, autoCheckRoaming, use1Socket, setSocketDF, enableDSCP | Phục hồi kênh, phát hiện đổi mạng, đánh dấu chất lượng dịch vụ |
| Video | minBitrate, maxBitrate, startupBitrate, minMbBr, maxMbBr, maxWidth, maxHeight, codecMaxFps, profileH264, levelH264, x264Preset, x264Tune, x265Preset, x265Tune, hwVideoEncoder, rateControl, h264Decoder, vieHevcEncEnable, vieHevcDecoder | Giới hạn chất lượng, chọn bộ mã hóa cứng/mềm, cấu hình H.264/H.265 |
| Âm thanh | audioSampleRate, audioChannel, audioBitrate, opusComplex, audioEngine, audioEchoCancellation, aecForMobile, aecOptimize, audioNoiseSuppression, audioHighPassFilter, audioGainControl, agcMode, agcMaxLevel, agcGain, agcTargetLevel, audioVoiceDetection, audioNSLevel, audioVDLevel, micSource | Mẫu âm thanh, xử lý tiếng vọng, tăng ích, khử nhiễu, phát hiện giọng nói |
| Chia sẻ màn hình | minShrScreenBr, maxShrScreenBr, minMbShrScreenBr, maxMbShrScreenBr, minShrScreenRes, maxShrScreenRes, shrScreenFps | Giới hạn riêng cho luồng chia sẻ màn hình |
| Mã hóa và phục hồi | keyFrameIntervalMs, videoNack, audioNack, videoFec, rembPacket, timebaseEncoding, frameDropper, maxPacketSize, maxRetryInitZRTP, timeSecTryNewZRTP | Chu kỳ khóa hình, phục hồi mất gói, thử lại bắt tay |
| Chất lượng và chẩn đoán | appLog, recordPacket, logQualityChange, durationCheckNoReportSec, timeUdpLog, poorSignalTime, poorSignalPeriod, lossPkgRatePoor, lossPkgRateNormal | Ghi nhật ký, ghi gói, ngưỡng chất lượng |
| Nhóm | maxUsers, gridMaxUserLow, gridMaxUserMedium, gridMaxUserHigh, joinTime, hostCall, groupId | Sức chứa và bố cục nhóm |

Ghi chú: danh sách trên là các khóa tiêu biểu, không phải toàn bộ không gian cấu hình. Giá trị mặc định và giá trị hiệu lực theo phiên chưa được xác lập.

### 3.4. Cấu hình máy chủ

| Khóa | Kiểu | Ý nghĩa | Mức |
|---|---|---|---|
| servers | danh sách | Máy chủ ứng viên | Q |
| hostCall | số | Định danh phiên do máy chủ cấp | Q |
| rtpServer | chuỗi địa chỉ | Điểm nhận RTP | Q |
| rtcpAddress | chuỗi địa chỉ | Điểm nhận RTCP | Q |
| partnerServer | chuỗi địa chỉ | Máy chủ phía đối tác | Q |
| p2pAddress | chuỗi địa chỉ | Địa chỉ ngang hàng khi kết nối trực tiếp | Q |
| supportIPv4, preferIPv6 | giá trị luận lý | Chọn họ địa chỉ | Q |
| supportTCP, forceTCP, tcpServers | giá trị luận lý/danh sách | Chọn kênh TCP và máy chủ TCP | Q |
| fallbackServers | danh sách | Máy chủ dự phòng | Q |
| numSelectedServer | số | Số máy chủ được chọn | Q |
| timeWaitSelectServer | thời gian | Ngưỡng chờ chọn máy chủ | Q |
| timeWaitInitServer | thời gian | Ngưỡng chờ khởi tạo máy chủ | Q |
| maxSwitchServer | số | Số lần chuyển máy chủ tối đa | Q |
| thresholdSwitch, thresholdBadSwitch | số | Ngưỡng chuyển do chất lượng hoặc lỗi | Q |
| selectServer2Side | giá trị luận lý | Chọn máy chủ từ hai phía | Q |
| zone, cacheType | số/chuỗi | Vùng địa lý và kiểu bộ nhớ đệm máy chủ | Q |
| relayTime, initSuccessTime | thời gian | Thời điểm chuyển tiếp và khởi tạo thành công | Q |

---

## 4. Máy trạng thái cuộc gọi một-một

### 4.1. Tập trạng thái

| Trạng thái | Ý nghĩa | Đầu ra giao diện | Mức |
|---|---|---|---|
| Free | Không có cuộc gọi hiện tại | Cửa sổ cuộc gọi ẩn hoặc ở trạng thái trống | Q |
| Dialing | Bên gọi đã gửi yêu cầu, chờ kết quả | Hiển thị trạng thái đang gọi | Q |
| Ringring | Bên gọi nhận biết đối tác đang đổ chuông | Âm thanh chờ và trạng thái đổ chuông | Q |
| Incoming | Bên nhận đang được đổ chuông | Nút chấp nhận/từ chối | Q |
| Checking | Bên nhận kiểm tra thiết bị, bộ mã hóa, kết nối sơ bộ | Trạng thái kiểm tra | Q |
| ZRTP success | Bắt tay khóa phương tiện thành công | Chuyển sang kết nối | Q/S |
| Connecting | Đang thiết lập kênh phương tiện | Trạng thái kết nối | Q |
| InCall | Âm thanh/hình ảnh đang truyền | Đồng hồ cuộc gọi, điều khiển thiết bị | Q |
| Ending | Đang dừng thiết bị và gửi kết thúc | Trạng thái kết thúc | Q |
| End | Đã kết thúc, chờ dọn dẹp | Thông báo lý do, đóng cửa sổ | Q/S |

### 4.2. Luật chuyển trạng thái

| Từ | Sự kiện | Điều kiện | Đến | Đầu ra |
|---|---|---|---|---|
| Free | Yêu cầu gọi | Có đối tác, mã cuộc gọi, phiên hợp lệ | Dialing | Gửi yêu cầu; mở thiết bị sơ bộ |
| Dialing | Phản hồi gọi thành công | Có máy chủ và thông tin bộ mã hóa | Ringring hoặc Connecting | Chọn máy chủ; chuẩn bị phương tiện |
| Dialing | Phản hồi lỗi | Mã lỗi khác 0 | End | Thông báo lỗi; dọn dẹp |
| Ringring | Đối tác chấp nhận | Có tín hiệu chấp nhận | Checking hoặc Connecting | Bắt đầu bắt tay khóa |
| Incoming | Người dùng chấp nhận | Thiết bị và quyền hợp lệ | Checking | Gửi chấp nhận; kiểm tra kết nối |
| Incoming | Người dùng từ chối | Không có điều kiện thêm | End | Gửi từ chối; đóng cửa sổ |
| Checking | Bắt tay khóa thành công | Có mã phiên và địa chỉ máy chủ | ZRTP success | Thiết lập SRTP |
| ZRTP success | Kênh phương tiện sẵn sàng | Có luồng RTP/RTCP | Connecting | Bắt đầu truyền |
| Connecting | Gói phương tiện đầu tiên | Khóa và kênh hợp lệ | InCall | Đồng hồ cuộc gọi; số liệu chất lượng |
| InCall | Kết thúc cục bộ | Không có điều kiện thêm | Ending | Gửi kết thúc; dừng thiết bị |
| InCall | Kết thúc từ xa | Nhận tín hiệu kết thúc | Ending | Dừng thiết bị; ghi lý do |
| InCall | Mất kết nối | Vượt ngưỡng phục hồi | Ending | Thông báo mất kết nối |
| Ending | Dọn dẹp xong | Thiết bị đã dừng | End hoặc Free | Ghi nhật ký; đóng cửa sổ |

### 4.3. Trình tự thiết lập

| Bước | Bên gọi | Bên nhận | Mức |
|---|---|---|---|
| 1 | Gửi yêu cầu gọi kèm đối tác, loại cuộc gọi, phiên | — | Q/S |
| 2 | Nhận kết quả gọi và danh sách máy chủ | — | Q/S |
| 3 | Chọn máy chủ, mở kênh sơ bộ, gửi tín hiệu đổ chuông | Nhận tín hiệu đến và thông tin bộ mã hóa | Q/S |
| 4 | Chờ chấp nhận | Hiển thị giao diện đến; kiểm tra thiết bị/quyền | Q |
| 5 | Nhận chấp nhận; bắt tay khóa | Gửi chấp nhận; bắt tay khóa | Q/S |
| 6 | Thiết lập SRTP và truyền phương tiện | Thiết lập SRTP và truyền phương tiện | Q/S |
| 7 | Kết thúc; dừng thiết bị; ghi lý do | Kết thúc; dừng thiết bị; ghi lý do | Q/S |

### 4.4. Lý do kết thúc

| Nhóm lý do | Ví dụ | Hành vi |
|---|---|---|
| Cục bộ | Người dùng gác máy | Gửi kết thúc; dừng thiết bị |
| Từ xa | Đối tác gác máy | Dừng thiết bị; hiển thị trạng thái |
| Từ chối/bận | Đối tác từ chối hoặc đang bận | Kết thúc sớm; thông báo |
| Không trả lời | Hết thời gian đổ chuông | Kết thúc; ghi lý do |
| Mạng | Mất kết nối, chuyển máy chủ thất bại | Thử phục hồi trong giới hạn; kết thúc khi vượt ngưỡng |
| Thiết bị | Mất micro, camera, loa | Thông báo; chuyển thiết bị dự phòng hoặc kết thúc |
| Nhóm | Chủ phòng kết thúc, bị mời ra, phòng đầy | Kết thúc phía người dùng; thông báo |

---

## 5. Máy trạng thái cuộc gọi nhóm

### 5.1. Vai trò

| Vai trò | Quyền chính | Mức |
|---|---|---|
| Chủ phòng | Mời, mời ra, kết thúc phòng, quản lý chia sẻ màn hình; quyền tắt tiếng thành viên theo chính sách | Q/S |
| Thành viên | Tham gia, rời, tắt tiếng cục bộ, chia sẻ màn hình theo quyền | Q |
| Người chia sẻ | Gửi luồng màn hình; trong nhóm chỉ một người tại một thời điểm | Q |

### 5.2. Trạng thái nhóm

| Trạng thái | Ý nghĩa | Mức |
|---|---|---|
| Idle | Chưa tham gia phòng | Q |
| Requesting | Đang yêu cầu tạo hoặc tham gia phòng | Q |
| Joining | Đang kết nối máy chủ nhóm và đồng bộ thành viên | Q |
| InCall | Đang trong phòng, có thể có nhiều thành viên | Q |
| Leaving | Đang rời phòng | Q |
| Ended | Phòng đã kết thúc hoặc người dùng đã ra | Q |

### 5.3. Sự kiện và hành động nhóm

| Hành động | Hướng | Đầu vào chính | Đầu ra chính | Mức |
|---|---|---|---|---|
| Tạo/yêu cầu cuộc gọi nhóm | cục bộ → điều khiển | Nhóm, danh sách mời, loại cuộc gọi | Yêu cầu phòng | Q |
| Tham gia phòng | cục bộ → máy chủ | hostCall, groupId, thông tin người dùng | Trạng thái tham gia | Q |
| Cập nhật phòng | máy chủ → cục bộ | Số thành viên, thông tin chủ phòng | Danh sách thành viên mới | Q |
| Thành viên vào | máy chủ → cục bộ | partnerId, hồ sơ | Hiển thị thành viên mới | Q |
| Thành viên rời | máy chủ → cục bộ | partnerId, lý do | Cập nhật giao diện | Q |
| Tắt tiếng thành viên | chủ phòng → máy chủ | partnerId, trạng thái | Thành viên bị tắt tiếng | Q |
| Mời ra | chủ phòng → máy chủ | partnerId | Thành viên bị loại | Q |
| Chia sẻ màn hình | thành viên → máy chủ | shareScreenId, nguồn hình | Bật/tắt luồng chia sẻ | Q |
| Kết thúc phòng | chủ phòng → máy chủ | hostCall, lý do | Tất cả thành viên kết thúc | Q |
| Rời phòng | thành viên → máy chủ | hostCall, lý do | Thành viên rời | Q |

### 5.4. Luật nhóm

| Luật | Điều kiện | Kết quả | Mức |
|---|---|---|---|
| Chỉ chủ phòng mời ra | Vai trò là chủ phòng | Yêu cầu mời ra được chấp nhận | Q/S |
| Chỉ chủ phòng tắt tiếng người khác | Vai trò là chủ phòng | Yêu cầu tắt tiếng được chấp nhận | S |
| Một người chia sẻ màn hình | Đã có người chia sẻ | Người khác nhận thông báo và không thể chia sẻ | Q |
| Sức chứa phòng | Số thành viên đạt giới hạn | Thành viên mới nhận thông báo phòng đầy | Q |
| Phiên bản không tương thích | Một bên không hỗ trợ nhóm | Thông báo không thể tham gia | Q |
| Chủ phòng kết thúc | Chủ phòng gửi kết thúc | Toàn bộ phòng kết thúc | Q |
| Bị mời ra | Chủ phòng gửi yêu cầu | Thành viên nhận thông báo và rời phòng | Q |

### 5.5. Trạng thái thành viên

| Trạng thái | Ý nghĩa | Mức |
|---|---|---|
| Connecting | Đang kết nối với phòng | Q |
| Ringing | Đang được đổ chuông | Q |
| Busy | Thành viên đang bận | Q |
| Reject | Thành viên từ chối | Q |
| NotPickup | Không nhấc máy | Q |
| NotRingRing | Không đổ chuông được | Q |
| LeaveCall | Đã rời cuộc gọi | Q |
| InCall | Đang trong cuộc gọi | Q |
| Disconnected | Mất kết nối | Q |

---

## 6. Thiết lập và bảo vệ phương tiện

### 6.1. Mô hình truyền

| Thuộc tính | Quan sát | Mức |
|---|---|---|
| Giao thức phương tiện | RTP/RTCP | Q |
| Họ địa chỉ | IPv4 và IPv6 | Q |
| Kênh ưu tiên | UDP | Q/S |
| Kênh dự phòng | TCP | Q |
| Máy chủ chuyển tiếp | Có, cho một-một và nhóm | Q |
| SFU | Có, cho nhóm | Q/S |
| ICE/STUN/TURN tiêu chuẩn | Không thấy thành phần tương ứng trong artifact | ? |
| Địa chỉ ngang hàng | Có địa chỉ P2P riêng khi kết nối trực tiếp | Q |
| Đổi mạng | Có cơ chế đặt lại kênh và kiểm tra roaming | Q |

### 6.2. Chọn máy chủ

Tập ứng viên:

S = S_primary ∪ S_fallback

Tập khả dụng:

F = { s ∈ S : family(s) ∈ A_allowed, transport(s) ∈ T_allowed, reach(s) ≤ T_select }

Xếp hạng định tính:

rank(s) = (zone_match(s) ↓, RTT(s) ↑, loss(s) ↑, load(s) ↑, history_failure(s) ↑)

Chọn:

s* = argmin rank(s), s ∈ F

Luật chuyển:

| Điều kiện | Hành động | Mức |
|---|---|---|
| Không có máy chủ trong F | Thử máy chủ dự phòng; hết danh sách dẫn đến kết thúc | S |
| rank(current) − rank(best) > thresholdSwitch | Chuyển sang best | S |
| current lỗi liên tiếp > thresholdBadSwitch | Chuyển sang best | S |
| Số lần chuyển đạt maxSwitchServer | Dừng chuyển; kết thúc hoặc giữ kết nối hiện tại | S |
| Hai phía chọn khác nhau | Dùng lựa chọn chung hoặc máy chủ dự phòng | S |
| Kết nối sơ bộ còn hiệu lực | Tái sử dụng để giảm thời gian thiết lập | S |

Ghi chú: trọng số chính xác của rank và giá trị ngưỡng chưa được xác lập; bảng mô tả thứ tự ưu tiên quan sát được, không phải công thức nội bộ.

### 6.3. Bắt tay khóa phương tiện

| Bước | Đầu vào | Đầu ra | Mức |
|---|---|---|---|
| 1 | Yêu cầu khởi tạo từ một phía | Máy chủ trả mã phiên và địa chỉ RTP/RTCP | Q/S |
| 2 | Hai phía nhận thông tin máy chủ | Cùng một bối cảnh khóa | Q/S |
| 3 | Trao đổi mã/token | Bối cảnh SRTP được thiết lập | Q/S |
| 4 | Kiểm tra kênh | Kênh RTP/RTCP sẵn sàng | Q/S |
| 5 | Thất bại | Thử lại theo giới hạn; chuyển máy chủ; kết thúc khi hết | S |

Tên “ZRTP” xuất hiện trong artifact. Tài liệu dùng cụm “bắt tay kiểu ZRTP” để tránh khẳng định đây là ZRTP chuẩn; cơ chế cụ thể có sự tham gia của máy chủ.

### 6.4. Hồ sơ SRTP

| Hồ sơ | Thành phần | Mức |
|---|---|---|
| AES_CM_128_HMAC_SHA1_80 | AES-CM-128; HMAC-SHA1; thẻ 80 bit | Q |
| AES_CM_128_HMAC_SHA1_32 | AES-CM-128; HMAC-SHA1; thẻ 32 bit | Q |
| AES_CM_128_NULL_AUTH | AES-CM-128; không xác thực | Q |
| SRTP | Bảo vệ luồng RTP | Q |
| SRTCP | Bảo vệ luồng RTCP | Q |
| Tắt SRTP khi ghi gói | Chế độ chẩn đoán | Q |

### 6.5. Phản hồi RTP/RTCP

| Cơ chế | Vai trò | Mức |
|---|---|---|
| NACK | Yêu cầu gửi lại gói bị mất | Q |
| PLI/FIR | Yêu cầu khóa hình | Q |
| REMB | Ước lượng băng thông phía nhận | Q |
| Transport-wide CC | Phản hồi giao thông cho điều khiển tắc nghẽn | Q |
| TMMBR/TMMBN | Giới hạn băng thông tạm thời | Q |
| RED/ULPFEC | Phục hồi lỗi bằng mã dư | Q |
| Abs-send-time | Mốc thời gian gửi tuyệt đối | Q |

---

## 7. Bộ mã hóa và đường ống phương tiện

### 7.1. Âm thanh

| Bộ mã hóa | Trạng thái quan sát | Vai trò | Mức |
|---|---|---|---|
| Opus | Có tên, có thư viện, có cấu hình độ phức tạp | Bộ mã hóa chính | Q/S |
| G.711 PCMU | Có tên | Dự phòng/tương thích | Q |
| G.711 PCMA | Có tên | Dự phòng/tương thích | Q |
| G.722 | Có tên trong thư viện | Chưa xác lập mức sử dụng trong phiên | ? |
| iLBC | Có tên trong thư viện | Chưa xác lập mức sử dụng trong phiên | ? |
| iSAC | Có tên trong thư viện | Chưa xác lập mức sử dụng trong phiên | ? |

Xử lý âm thanh:

| Thành phần | Vai trò | Mức |
|---|---|---|
| Khử tiếng vọng | Giảm hồi tiếp từ loa vào micro | Q |
| Tăng ích tự động | Ổn định mức tín hiệu | Q |
| Khử nhiễu | Giảm nền | Q |
| Lọc thông cao | Loại thành phần tần số thấp | Q |
| Phát hiện giọng nói | Hỗ trợ trộn và trạng thái nói | Q |
| Phát hiện tắt tiếng | Nhận biết micro bị tắt | Q |
| Âm thanh nổi/đa kênh | Có cấu hình kênh | Q/S |

### 7.2. Hình ảnh

| Bộ mã hóa | Trạng thái quan sát | Vai trò | Mức |
|---|---|---|---|
| H.264/AVC | Có tên; có đường phần mềm và phần cứng | Bộ mã hóa chính | Q |
| H.265/HEVC | Có tên; có đường phần mềm và phần cứng | Tùy chọn chất lượng cao | Q |
| VP8 | Có tên trong thư viện | Chưa xác lập mức sử dụng trong phiên | ? |
| VP9 | Có tên trong thư viện | Chưa xác lập mức sử dụng trong phiên | ? |
| AV1 | Có tên trong thư viện | Chưa xác lập mức sử dụng trong phiên | ? |
| OpenH264 | Có tên; hỗ trợ SVC và nội dung màn hình | Mã hóa phần mềm/nhóm | Q |
| x264/x265 | Có tên; cấu hình preset/tune | Mã hóa phần mềm | Q |

Đường ống:

| Giai đoạn | Đầu vào | Đầu ra | Mức |
|---|---|---|---|
| Thu nhận | Thiết bị camera hoặc nguồn màn hình | Khung hình thô | Q |
| Tiền xử lý | Khung hình thô | Khung hình đã chuyển đổi/giảm kích thước | Q/S |
| Mã hóa | Khung hình, tham số chất lượng | Gói nén | Q |
| Đóng gói | Gói nén | RTP | Q |
| Bảo vệ | RTP | SRTP | Q |
| Truyền | SRTP | Gói mạng | Q |
| Nhận | Gói mạng | SRTP/RTP | Q |
| Đệm/giải mã | RTP | Khung hình giải mã | Q |
| Hiển thị | Khung hình giải mã | Hình ảnh trên giao diện | Q |

### 7.3. Khác biệt một-một và nhóm

| Thuộc tính | Một-một | Nhóm | Mức |
|---|---|---|---|
| Mô hình | Ngang hàng hoặc chuyển tiếp | SFU simulcast/SVC; MCU chưa xác lập | Q/S |
| Tầng hình | Một luồng chính, có thể thích ứng | Nhiều tầng không gian/thời gian | Q/S |
| Chia sẻ màn hình | Chỉ trong cuộc gọi có hình ảnh | Một người chia sẻ tại một thời điểm | Q |
| Quyền quản lý | Hai bên | Chủ phòng có quyền mời ra/tắt tiếng | Q/S |

---

## 8. Điều khiển thích ứng

### 8.1. Vòng điều khiển

Các đại lượng:

| Đại lượng | Ý nghĩa | Nguồn |
|---|---|---|
| B_est | Băng thông khả dụng ước lượng | GCC/TWCC/REMB/khảo sát gói |
| B_target | Băng thông mục tiêu cho bộ mã hóa | Chính sách phiên |
| B_alloc | Băng thông cấp cho từng luồng | Bộ chia băng thông |
| L | Tỷ lệ mất gói | RTCP/NACK |
| RTT | Thời gian khứ hồi | RTCP/transport feedback |
| J | Độ dao động trễ | RTCP/đệm |
| Q | Trạng thái chất lượng | Tổng hợp L, RTT, J, B_est |

Luật tổng quát:

B_target = clamp( B_est × (1 − h), B_min, B_max )

Trong đó h là phần dự phòng cho tiêu đề, NACK, FEC và gói điều khiển. Giá trị h và các ngưỡng cụ thể chưa xác lập.

| Điều kiện | Hành động | Mức |
|---|---|---|
| B_est tăng ổn định trong nhiều chu kỳ | Tăng dần B_target theo bước giới hạn | S |
| B_est giảm hoặc L tăng | Giảm B_target nhanh hơn tốc độ tăng | S |
| L vượt ngưỡng xấu | Giảm độ phân giải/tần số hình hoặc yêu cầu khóa hình | S |
| RTT vượt ngưỡng | Giảm mức gửi; tránh tăng đột ngột | S |
| Kênh phục hồi | Tăng dần có trễ để tránh dao động | S |
| Không có phản hồi RTCP | Giữ mức hiện tại trong giới hạn; sau ngưỡng, giảm hoặc kết thúc | S |

### 8.2. Thang chất lượng hình

Tập cấu hình hình:

R = { (w_i, h_i, f_i, b_i) }

Chọn mức i lớn nhất thỏa:

b_i ≤ B_alloc và w_i ≤ W_max và h_i ≤ H_max và f_i ≤ F_max

| Tham số | Ý nghĩa | Mức |
|---|---|---|
| w_i, h_i | Kích thước khung hình | Q |
| f_i | Tần số khung hình | Q |
| b_i | Băng thông mục tiêu | Q |
| W_max, H_max | Giới hạn kích thước | Q |
| F_max | Giới hạn tần số | Q |
| Keyframe interval | Chu kỳ khóa hình | Q |
| Screen content mode | Chế độ nội dung màn hình | Q |
| SVC/simulcast | Số tầng và phân bổ | Q/S |

### 8.3. Trạng thái chất lượng

| Trạng thái | Ý nghĩa | Đầu ra giao diện | Mức |
|---|---|---|---|
| Good | Không có dấu hiệu suy giảm rõ rệt | Không hiển thị cảnh báo | S |
| Fair | Có suy giảm nhẹ hoặc ngắn | Cảnh báo nhẹ | S |
| Poor | Mất gói/trễ cao kéo dài | Cảnh báo chất lượng | S |
| Unstable | Kết nối dao động | Thông báo kết nối không ổn định | Q |
| Lost | Mất kết nối | Thông báo mất kết nối | Q |

Ngưỡng chất lượng là tham số cấu hình; tài liệu không khẳng định giá trị số cụ thể.

---

## 9. Thiết bị và quyền

### 9.1. Nhóm thiết bị

| Nhóm | Vai trò | Sự kiện | Mức |
|---|---|---|---|
| Camera | Thu hình | Cắm/rút, bận, đổi độ phân giải | Q |
| Micro | Thu âm | Cắm/rút, tắt tiếng, mức tín hiệu | Q |
| Loa | Phát âm | Cắm/rút, tắt tiếng, mức âm lượng | Q |
| Màn hình | Chia sẻ nội dung | Chọn nguồn, mất nguồn, mất quyền | Q |

### 9.2. Hành vi chung

| Tình huống | Hành vi | Mức |
|---|---|---|
| Thiết bị mặc định không có | Hiển thị thông báo; cho phép chọn thiết bị khác | Q |
| Thiết bị bị rút | Thông báo; dừng luồng tương ứng; thử thiết bị khác | Q |
| Thiết bị cắm lại | Phát hiện; cập nhật danh sách; có thể phục hồi luồng | Q |
| Thiết bị bận | Thông báo; giữ thiết bị hiện tại hoặc yêu cầu chọn lại | Q |
| Quyền bị từ chối | Thông báo; hướng dẫn mở phần quyền của hệ điều hành | Q |
| Thiết bị không hỗ trợ định dạng | Chuyển định dạng/độ phân giải phù hợp | Q |

---

## 10. Chia sẻ màn hình

### 10.1. Nguồn chia sẻ

| Nguồn | Mô tả | Nền tảng quan sát | Mức |
|---|---|---|---|
| Toàn bộ màn hình | Một màn hình vật lý | Windows, Darwin | Q |
| Cửa sổ | Một cửa sổ ứng dụng | Windows, Darwin | Q |
| Ứng dụng | Nhóm cửa sổ của một ứng dụng | Windows | Q/S |
| Vùng màn hình | Vùng được chọn | Windows | Q/S |

### 10.2. Hợp đồng chia sẻ

| Thành phần | Ý nghĩa | Mức |
|---|---|---|
| shareScreenId | Định danh phiên chia sẻ | Q |
| hostCall | Định danh phiên nhóm | Q |
| callId | Định danh cuộc gọi | Q |
| status | Bật/tắt/đang chia sẻ | Q |
| userId | Người chia sẻ | Q |
| audioState, videoState | Trạng thái âm thanh/hình ảnh của người chia sẻ | Q |
| data | Thông tin bổ sung | Q |

### 10.3. Luật và lỗi

| Tình huống | Hành vi | Mức |
|---|---|---|
| Nhóm đã có người chia sẻ | Từ chối yêu cầu; thông báo chờ | Q |
| Mất nguồn chia sẻ | Dừng chia sẻ; thông báo | Q |
| Mất quyền ghi màn hình | Thông báo và hướng dẫn cấp quyền | Q |
| Lỗi bắt khung hình | Thử nguồn dự phòng; thông báo lỗi | Q |
| Chia sẻ trong cuộc gọi âm thanh | Không khả dụng; yêu cầu chuyển sang cuộc gọi có hình ảnh | Q |

---

## 11. Chẩn đoán và chất lượng

### 11.1. Số liệu mạng

| Khóa | Ý nghĩa | Đơn vị |
|---|---|---|
| rtt | Thời gian khứ hồi tổng | ms |
| remoteRtt | Thời gian khứ hồi phía đối tác | ms |
| audioRtt, videoRtt | Thời gian khứ hồi theo luồng | ms |
| inputBw, outputBw | Băng thông vào/ra | bps |
| inputBwWithHeader, outputBwWithHeader | Băng thông tính cả tiêu đề | bps |
| sendBwEstimate, remoteBwEstimate | Ước lượng băng thông gửi/phía xa | bps |
| congestionRatio | Mức tắc nghẽn tương đối | tỷ lệ |
| audioPacketLoss, remoteAudioLoss, remoteVideoLoss | Mất gói theo luồng | % |
| remoteVideoJitter | Dao động trễ hình ảnh | ms |
| audioPacketPerSec, videoPacketPerSec | Tốc độ gói | gói/giây |
| audioRtcpPacketRate, videoRtcpPacketRate | Tốc độ RTCP | gói/giây |
| totalAudioNack, totalVideoNack | Tổng yêu cầu gửi lại | số đếm |
| audioNackPktUpload, videoNackPktUpload | Yêu cầu gửi lại đã gửi | số đếm |
| audioNackBwUpload, videoNackBwUpload | Băng thông cho yêu cầu gửi lại | bps |

### 11.2. Số liệu hình ảnh

| Khóa | Ý nghĩa | Đơn vị |
|---|---|---|
| captureWidth, captureHeight | Kích thước thu nhận | pixel |
| encodeWidth, encodeHeight | Kích thước mã hóa | pixel |
| videoWidth, videoHeight | Kích thước hiển thị | pixel |
| captureFps, encodeFps, videoFps | Tần số thu nhận/mã hóa/hiển thị | khung/giây |
| recordFps, playoutFps | Tần số ghi/phát | khung/giây |
| videoEncodeTime, videoEncodeDelayTime, videoDecodeTime | Thời gian mã hóa/trễ mã hóa/giải mã | ms |
| decodeQueueSize, renderQueueSize | Độ sâu hàng đợi giải mã/hiển thị | khung |
| vidKeyFrameEncode, vidKeyFrameDecode | Số khóa hình đã mã hóa/giải mã | số đếm |
| vidEncCodecId, vidDecCodecId | Mã bộ mã hóa/giải mã | mã |
| vidHwEnc, vidHwDec | Dùng phần cứng cho mã hóa/giải mã | 0/1 |
| videoNoSignal | Không có tín hiệu hình | 0/1 |
| sendVideoBitrate | Băng thông hình đã gửi | bps |

### 11.3. Số liệu âm thanh

| Khóa | Ý nghĩa | Đơn vị |
|---|---|---|
| audioBitrate | Băng thông âm thanh | bps |
| audioDelayEstimate, videoDelayEstimate | Ước lượng trễ âm thanh/hình ảnh | ms |
| audioPacketLoss | Mất gói âm thanh | % |
| audioEncodeTime | Thời gian mã hóa âm thanh | ms |
| inputLevel, outputLevel, encLevel | Mức tín hiệu vào/ra/mã hóa | mức |
| audioSendBwEstimate | Ước lượng băng thông gửi âm thanh | bps |
| totalAudioLoss | Tổng mất gói âm thanh | số đếm |

### 11.4. Số liệu máy chủ và vận chuyển

| Khóa | Ý nghĩa |
|---|---|
| rtpServer, partnerServer, p2pAddress | Địa chỉ máy chủ/đối tác/ngang hàng |
| serverType, partnerServerType | Loại máy chủ của hai phía |
| cacheServerType | Loại máy chủ lấy từ bộ nhớ đệm |
| initNewServer | Có khởi tạo máy chủ mới |
| srtpMode, srtpRTCP | Chế độ bảo vệ SRTP/SRTCP |
| localFTime, partnerFTime | Mốc thời gian cục bộ/đối tác |
| bwProfileId | Hồ sơ băng thông đang dùng |

### 11.5. Nhật ký và ghi gói

| Thành phần | Vai trò | Mức |
|---|---|---|
| Nhật ký ứng dụng | Ghi sự kiện, trạng thái, lỗi | Q |
| Tệp số liệu | Lưu số liệu chất lượng theo phiên | Q |
| Ghi gói | Lưu luồng gói để chẩn đoán | Q |
| Phát lại gói | Nạp luồng gói đã ghi để kiểm tra | Q |
| Chế độ tắt SRTP khi ghi gói | Phục vụ chẩn đoán; không dùng cho triển khai thường | Q |

---

## 12. Bảo mật và riêng tư

| Hạng mục | Quan sát | Hệ quả |
|---|---|---|
| Kênh cục bộ | AES-128-CBC; biểu diễn thập lục phân; xác nhận mức ứng dụng | Giảm nguy cơ đọc trực tiếp trên kênh; chưa xác lập bảo vệ phát lại |
| Phương tiện | SRTP/SRTCP; hồ sơ AES-CM-128 | Luồng RTP/RTCP được bảo vệ trên đoạn truyền |
| Nhóm SFU | Máy chủ phân phối luồng | Không kết luận mã hóa đầu-cuối; máy chủ có thể thấy phương tiện |
| Chữ ký Windows | Có chữ ký Authenticode; nhà phát hành VNG Group | Chưa xác minh chuỗi tin cậy trong tài liệu |
| Chữ ký Darwin | Hardened runtime; quyền camera/micro; không sandbox; quyền JIT/bộ nhớ thực thi | Chưa xác minh hiệu lực chữ ký trong tài liệu |
| Tệp cấu hình | Tệp INI trong thư mục nền | Có thể chứa tham số vận hành; chưa xác lập bảo vệ nội dung |
| Nhật ký | Có nhật ký ứng dụng và số liệu | Cần kiểm soát quyền đọc tệp khi triển khai |
| Ký hiệu chẩn đoán | Windows có tệp PDB; Darwin còn nhiều tên biểu tượng | Tăng khả năng lộ cấu trúc nội bộ; nên loại bỏ khỏi bản phát hành |

---

## 13. Lỗi và phục hồi

| Nhóm lỗi | Ví dụ | Thông báo/đầu ra | Hướng phục hồi |
|---|---|---|---|
| Kênh cục bộ | Kênh chưa sẵn sàng; sai mã kênh; gói không hợp lệ | “Ipc not ready”, “wrong ipcId”, “Invalid json data” | Bỏ qua gói; ghi nhật ký; yêu cầu khởi tạo lại |
| Quyền | Micro/camera/màn hình bị từ chối | Hướng dẫn mở phần quyền | Mở phần quyền; yêu cầu lại |
| Thiết bị | Không tìm thấy micro/loa/camera; thiết bị bận | Thông báo thiếu thiết bị | Chọn thiết bị khác; thử lại |
| Mạng | Không kết nối máy chủ; mất gói cao; mạng đổi | “Cannot connect”, “Connection is unstable” | Chọn lại máy chủ; đặt lại kênh; giới hạn thử lại |
| Máy chủ | Chuyển máy chủ thất bại; hết máy chủ dự phòng | Trạng thái kết nối xấu | Kết thúc hoặc yêu cầu gọi lại |
| Phương tiện | Lỗi mã hóa/giải mã; mất khóa hình | Cảnh báo chất lượng | Yêu cầu khóa hình; đổi cấu hình |
| Nhóm | Phòng đầy; không tương thích; bị mời ra; chủ phòng kết thúc | Thông báo tương ứng | Rời phòng; cập nhật ứng dụng; thử lại |
| Phiên bản | Đối tác không hỗ trợ âm thanh/hình ảnh/nhóm | Thông báo phiên bản | Yêu cầu cập nhật |

---

## 14. Điểm chưa xác lập

| Câu hỏi | Trạng thái |
|---|---|
| Giá trị mặc định của các ngưỡng thời gian, băng thông, kích thước hình | Chưa xác lập |
| Trọng số chính xác của thuật toán xếp hạng máy chủ | Chưa xác lập |
| Nguồn và cách tạo vật liệu khóa của tầng thông điệp cục bộ | Chưa xác lập |
| Kiểu đệm chính xác của tầng thông điệp cục bộ | Chưa xác lập |
| Mức bảo vệ phát lại của kênh cục bộ | Chưa xác lập |
| Bộ mã hóa thực tế được chọn cho từng phiên | Chưa xác lập |
| Chế độ MCU có được dùng trong triển khai hiện tại | Chưa xác lập |
| Mức độ tương đương hành vi giữa slice arm64 và x86_64 | Chưa xác lập |
| Vai trò của QtNetwork/QtWebSockets trên Darwin | Chưa xác lập |
| Vai trò của thư viện phụ zocr_vision trên Darwin | Chưa xác lập |
| Quan hệ tiến trình chính xác giữa ZaloCall và ứng dụng điều khiển | Chưa xác lập |
| Có hay không mã hóa đầu-cuối trong chế độ nhóm | Chưa xác lập |
| Cơ chế lưu và bảo vệ tệp cấu hình/nhật ký ở cấp hệ điều hành | Chưa xác lập |

---

## 15. Phụ lục: đối chiếu nhanh Windows ↔ Darwin

| Hạng mục | Windows | Darwin |
|---|---|---|
| Định dạng | PE32 x86 | Mach-O universal x86_64 + arm64 |
| Kênh cục bộ | Named pipe | AF_UNIX |
| Mã hóa thông điệp cục bộ | AES-128-CBC dạng thập lục phân (cùng họ; xác lập trực tiếp trên Darwin) | AES-128-CBC dạng thập lục phân |
| Xác nhận | Có dấu hiệu xác nhận mức ứng dụng | Có, chuỗi “ack” |
| Camera | DirectShow | AVFoundation |
| Màn hình | DXGI Desktop Duplication; GDI; Magnifier | CGDisplayStream; CGWindowList |
| Âm thanh | Windows Audio Session/Core Audio; WinMM dự phòng | CoreAudio; AudioUnit |
| Mã hóa hình phần cứng | D3D11VA cho giải mã; bộ mã hóa phần mềm | VideoToolbox cho H.264/H.265 |
| Quyền hệ điều hành | Quyền thiết bị của Windows; DXGI phiên 0 bị hạn chế | TCC: micro, camera, ghi màn hình |
| Đóng gói giao diện | Ứng dụng Qt thông thường | Ứng dụng agent, không hiện Dock |
| Chữ ký | Authenticode | Hardened runtime; quyền camera/micro; không sandbox |
| Thành phần phụ | PDB và tệp build SHA | zocr_vision, QtNetwork, QtWebSockets |

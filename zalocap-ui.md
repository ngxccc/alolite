# ZaloCap — Đặc tả giao diện

Mọi kích thước là đơn vị logic (px thiết kế) ở hệ số giao diện 1.0; hệ số giao diện nhân vào kích thước, không nhân vào cỡ chữ tính bằng point.
Nguồn: ZaloCap macOS (Darwin).

## 1. Cấu trúc màn hình

| Thành phần | Vai trò |
|---|---|
| Nền chụp | Ảnh màn hình đã chụp, tối đi ngoài vùng chọn |
| Vùng chọn | Hình chữ nhật có viền nét đứt và 8 tay nắm |
| Thanh công cụ nổi | Nhóm màu, nhóm hình, công cụ vẽ/chữ/blur, tùy chọn, hoàn tác, OCR |
| Thanh hành động | Exit, Forward, Send to My Cloud, Send, Save, Copy, Done |
| Kính lúp | Ảnh phóng to cạnh con trỏ khi chọn vùng |
| Toast | Thông báo nổi giữa màn hình |
| Gợi ý (hint) | Hướng dẫn thao tác ở đáy màn hình |
| Bong bóng OCR | Gợi ý OCR cạnh vùng chọn |
| Hộp thoại kết quả OCR | Nội dung nhận dạng, nút Copy/Share |

## 2. Hệ kích thước

### 2.1 Bộ kích thước thanh công cụ

| Hằng | Giá trị |
|---|---|
| Nút chuẩn | 36 × 36 |
| Biểu tượng trong nút | 16 × 16 |
| Nút phụ | 28 × 28 |
| Biểu tượng nút phụ | 22 × 22 |
| Khoảng cách chuẩn | 8 |
| Khoảng cách nhỏ | 4 |
| Chỉ báo công cụ đang chọn | 16 |
| Độ dày viền tùy chọn đang chọn | 1.5 |
| Ngưỡng bắt tay nắm | 8 |

### 2.2 Bộ kích thước thanh hành động / OCR

| Hằng | Giá trị |
|---|---|
| Nút hành động | 45 × 45 |
| Biểu tượng | 24 × 24 |
| Khoảng cách nhỏ | 4 |
| Khoảng cách nhỏ cho OCR | 18 |
| Nút biểu tượng + chữ | 48 × 32 |

## 3. Bảng màu

### 3.1 Màu nhấn và trạng thái

| Vai trò | Giá trị |
|---|---|
| Xanh Zalo (nhấn, viền chọn, biểu tượng hoạt động, viền tùy chọn) | `#0068FF` |
| Nền nút đang chọn | `#E6F0FF` |
| Nền nút thường | `#FFFFFF` |
| Màu biểu tượng thường (nút tối) | `#FFFFFF` |
| Nền nút tối thường | `#222222` |
| Nền nút tối đang chọn | `#000000` |
| Nền tùy chọn đang mở | `#EAEFF7` |
| Nền tùy chọn thường | `#FFFFFF` |
| Viền tùy chọn đang chọn (widget chọn) | `#AAAAAA` |
| Nền mục không được chọn / lớp làm tối | `rgba(51, 51, 51, 128)` |
| Viền vùng đang di chuyển | `#CBCBCB` |
| Đường phân cách | `#E5E5E5` |
| Màu nhấn phụ của hộp thoại OCR | `#005AE0` |
| Chữ tiêu đề hộp thoại OCR | `#081B3A` |
| Nền hộp thoại OCR | `#F3F4F6` |
| Xanh Done | `#00B64D` |

### 3.2 Màu chế độ chụp cuộn

| Vai trò | Giá trị |
|---|---|
| Nền thanh bên | `#222222` |
| Nền thanh đáy | `#5F5F5F` |
| Nền nút đang chọn | `#707070` |
| Nền nút thường | trong suốt |
| Viền vùng chọn | `#4C9AFF` |
| Bút mặc định | `#FF0000` |

### 3.3 Màu khác

| Vai trò | Giá trị |
|---|---|
| Nền gợi ý (hint) | `rgba(51, 51, 51, 192)` |
| Nền toast | `rgba(0, 0, 0, 200)` |
| Nền nhãn chữ sáng | `rgba(255, 255, 204, 161)` (alpha 62.7%) |
| Nền nhãn chữ tối | `rgba(187, 187, 187, 161)` (alpha 62.7%) |
| Đường phân cách dạng mảnh | `#666666` |
| Biểu tượng undo/redo nhỏ | `#4A4A4A` |
| Biểu tượng undo/redo mờ | `#A4A4A4` |

## 4. Chữ

- Họ chữ: `Segoe UI`.
- Bộ chữ đi kèm: Display, Display Light, Display Semilight, Display Semibold, Display Bold, Text, Text Light, Text Semilight, Text Semibold, Text Bold, Small, Small Light, Small Semilight, Small Semibold, Small Bold.
- Độ đậm dùng trong giao diện: 450.
- Kiểu chữ dùng trong giao diện:

| Thành phần | Kiểu |
|---|---|
| Toast | trắng, 450, 14 px, `Segoe UI` |
| Bong bóng OCR (nhãn) | trắng, 450, 16 px, `Segoe UI` |
| Menu ngữ cảnh ô nhập chữ | đen, 12 px |
| Kính lúp | trắng, 14 px pixel |
| Gợi ý khởi đầu | trắng, 16 pt |
| Gợi ý vẽ | trắng, 12 pt và 10 pt; dòng tiêu đề 16 pt |
| Thanh chụp cuộn (chữ trên nút) | 12 pt |
| Hộp thoại OCR | nội dung co giãn theo tỉ lệ |

## 5. Thanh công cụ

### 5.1 Nhóm và thứ tự

| Nhóm | Nội dung |
|---|---|
| Màu | 4 ô màu tròn: đỏ, xanh lá, xanh dương, đen |
| Hình | hình chữ nhật, mũi tên, elip, đường thẳng |
| Công cụ | Text, Draw, Blur, Options, Undo, OCR |
| Tùy chọn mở rộng | Chọn cỡ bút (nhỏ/vừa/lớn), chọn màu |

### 5.2 Trạng thái nút

- Nền trắng, biểu tượng màu `#3A3A3A` khi rảnh.
- Nền `#E6F0FF`, biểu tượng `#0068FF` khi đang chọn.
- Chỉ báo công cụ đang chọn: 16 px, màu `#0068FF`, đặt dưới nút.
- Nút có bóng đổ: mờ 5, lệch 1, màu đen.

### 5.3 Nhãn và phím tắt

| Nút | Nhãn | Phím |
|---|---|---|
| Exit | Exit | ESC |
| Forward | Forward | — |
| Send to My Cloud | Send to My Cloud | — |
| Send | Send to current chat window | Enter |
| Save | Save | Ctrl+S |
| Copy | Copy | Ctrl+C |
| Done | Done | Enter |
| Text | Text | Alt+T |
| Draw | Draw | Alt+D |
| Arrow | Arrow | Alt+A |
| Rectangle | Rectangle | Alt+R |
| Circle | Circle | Alt+C |
| Blur | Blur | Alt+B |
| Undo | Undo | Ctrl+Z |
| Redo | Redo | Ctrl+Shift+Z |
| Move | Move | Alt+M |

## 6. Vùng chọn

- Viền: `#0068FF`, dày 2 px, nét đứt, đầu nét phẳng, góc vát.
- Tay nắm: 8 px, nét đặc, màu `#0068FF`, đầu nét vuông; gồm 4 góc và 4 cạnh.
- Vùng ngoài vùng chọn tối đi bằng lớp `rgba(51, 51, 51, 128)`.
- Vùng đang di chuyển có viền `#CBCBCB`.
- Khoảng cách nhận tay nắm: 8 px.
- Kích thước tối thiểu khi kéo: theo từng tay nắm; nhỏ hơn ngưỡng thì giữ nguyên hình.
- Kính lúp xuất hiện khi kéo hoặc đổi kích thước vùng chọn.

## 7. Kính lúp

| Thuộc tính | Giá trị |
|---|---|
| Ảnh phóng to | 128 × 128 |
| Độ phóng đại | 16× |
| Kích thước tổng | 128 × 164 |
| Dải nhãn dưới ảnh | 36 px |
| Cỡ chữ nhãn | 14 px |
| Nội dung nhãn | `(x, y)` |
| Màu chữ nhãn | trắng |
| Viền | màu nhấn `#0068FF` |

## 8. Công cụ vẽ

| Thuộc tính | Giá trị |
|---|---|
| Cỡ bút nhỏ | 2 px |
| Cỡ bút vừa | 4 px |
| Cỡ bút lớn | 8 px |
| Màu bút mặc định | `#FF0000` |
| Blur | khối 8 × 8 px |
| Góc mũi tên nhọn | 40°–75° |
| Góc mũi tên vuông góc | 75°–105° |
| Bề dày viền khi di chuyển hình | 1 px |
| Nền tô hình | không tô |

- Các công cụ: chữ nhật, elip, mũi tên, đường thẳng, nét tự do, tô khối (blur).
- Lịch sử: undo/redo không giới hạn quan sát được.

## 9. Công cụ chữ

- Chữ trong ảnh dùng họ `Segoe UI`.
- Ba cỡ chữ: nhỏ, vừa, lớn.
- Màu chữ: 4 lựa chọn; màu mặc định đỏ `#FF0000`.
- Nền sau chữ: sáng `rgba(255,255,204,161)` hoặc tối `rgba(187,187,187,161)`.
- Ô nhập chữ: nền trong suốt, chữ đen.
- Khi đang nhập: hiển thị viền vùng chữ; nhấn Enter để xác nhận, ESC để thoát.

## 10. Toast

| Thuộc tính | Giá trị |
|---|---|
| Nền | `rgba(0,0,0,200)` |
| Bo góc | 8 px |
| Đệm trong | 20 ngang, 14 dọc |
| Chữ | trắng, 450, 14 px, `Segoe UI` |
| Thời lượng mặc định | 2000 ms |
| Vị trí | giữa màn hình chứa con trỏ |

## 11. Gợi ý thao tác

- Nền: `rgba(51,51,51,192)`; chữ trắng.
- Nội dung gợi ý khởi đầu:
  - `Click & drag to select captured region`
  - `Hold Shift to move drawing`
  - `Press ESC to exit`
- Gợi ý mẹo: tiêu đề 16 pt, dòng mẹo 12 pt và 10 pt; nội dung `Trick: +T to type text`, `+D to draw`, `+C to draw circle`, `+A to draw arrow`, `+R to draw rectangle`.
- Gợi ý cỡ bút: `Pen size: small`, `Pen size: medium`, `Pen size: large`.

## 12. OCR

### 12.1 Bong bóng gợi ý

| Thuộc tính | Giá trị |
|---|---|
| Bo góc | 8 px |
| Đuôi nhọn | rộng 10 px |
| Chữ nhãn | trắng, 450, 16 px, `Segoe UI` |
| Đệm trong | 24 trên, 14 ba cạnh còn lại |
| Hành vi | tự ẩn sau thời gian hiển thị; bấm để đóng |

### 12.2 Hộp thoại kết quả

| Thuộc tính | Giá trị |
|---|---|
| Nền | `#F3F4F6` |
| Chữ tiêu đề | `#081B3A` |
| Màu nhấn / liên kết | `#005AE0` |
| Đường phân cách | `#E5E5E5`, cao 1 px |
| Chiều cao nội dung | tối thiểu 24, tối đa 240 |
| Chiều rộng tối đa | 360 |
| Ô nội dung | nền trong suốt, chữ đen |
| Nút | trong suốt, không viền |

- Nhãn: `Content`, `Copy`, `Share`.
- Thông báo: `No text detected in this image`, `An error occurred. Try again later.`.
- Chọn toàn bộ chữ trong kết quả để Copy/Share; kết quả hiển thị cạnh vùng chọn.

## 13. Chế độ chụp cuộn

| Thuộc tính | Giá trị |
|---|---|
| Thanh bên | nền `#222222` |
| Thanh đáy | nền `#5F5F5F` |
| Nút đang chọn | nền `#707070` |
| Nút thường | nền trong suốt, biểu tượng trắng |
| Viền vùng chọn | `#4C9AFF`, dày 1 px |
| Chữ trên nút | 12 pt |
| Chữ xem trước trang dài | 12 pt |
| Nút điều hướng | Capture, Edit, Crop; biểu tượng 24 × 24 |
| Ảnh xem trước | thu nhỏ trang, tiêu đề `Long Page`; tải trang kế tiếp khi cuộn hết |

## 14. Kho biểu tượng

| Nhóm | Kích thước gốc | Màu gốc |
|---|---|---|
| `light-*` (thanh công cụ, thanh hành động) | 45 × 45 | trắng / `#222` / xanh Done `#00B64D` |
| Biểu tượng nhỏ trong menu/nút phụ | 14–18 px | `#4A4A4A` |
| `msc_icons/*` (chế độ chụp cuộn) | 24 × 24 | trắng |
| Crop / zoom / move | 35–48 px | trắng, `#000`, `#FF0000` (debug) |
| Close (hộp thoại OCR) | 24 × 24 | `#081B3A` |
| Indicator mở rộng | 7 × 3 / 15 × 11 | `#E6F0FF` |
| OCR | 37 × 37 | đa sắc |
| Capture | 32 × 32 | `#0068FF` |

- Biểu tượng được tô lại theo màu trạng thái: rảnh `#3A3A3A`, hoạt động `#0068FF`.
- Nút Done luôn xanh `#00B64D`.

## 15. Chuỗi giao diện

| Chuỗi | Ngôn ngữ |
|---|---|
| Exit (ESC), Forward, Send to My Cloud, Send to current chat window (Enter) | Anh |
| Text (Alt+T), Draw (Alt+D), Arrow (Alt+A), Rectangle (Alt+R), Circle (Alt+C), Blur (Alt+B) | Anh |
| Undo (Ctrl+Z), Redo (Ctrl+Shift+Z), Done | Anh |
| Copy (Ctrl+C), Save (Ctrl+S) | Anh |
| Click & drag to select captured region, Hold Shift to move drawing, Press ESC to exit | Anh |
| Trick: +T to type text, +D to draw, +C to draw circle, +A to draw arrow, +R to draw rectangle | Anh |
| Pick colors/pen size, Draw shape, Blue, Yellow, Black | Anh |
| Small pen, Medium pen, Large pen | Anh |
| Content, Copy, Share, Select and copy text easily, Copy selected content | Anh |
| No text detected in this image, An error occurred. Try again later. | Anh |
| Save as | Anh |
| Bản dịch tiếng Việt tương ứng | Việt |

## 16. Giá trị chưa xác định

- Kích thước tối thiểu chính xác của vùng chọn theo từng tay nắm.
- Thứ tự cố định của 4 ô màu trong nhóm màu.
- Ba cỡ chữ cụ thể của công cụ Text (chỉ biết nhỏ/vừa/lớn).
- Hệ số giao diện mặc định áp dụng khi khởi động trên từng màn hình.
- Độ dài hiển thị của bong bóng OCR và toast khi nội dung dài.

## 17. Ánh xạ nút → tệp trong assets

### 17.1 Thanh công cụ nổi (ảnh chụp)

| Nút | Tệp | Kích thước gốc |
|---|---|---|
| Ô màu đỏ | `icons/color-opt-red.png` | 56 × 56 |
| Ô màu xanh lá | `icons/color-opt-green.png` | 56 × 56 |
| Ô màu xanh dương | `icons/color-opt-blue.png` | 56 × 56 |
| Ô màu đen | `icons/color-opt-black.png` | 56 × 56 |
| Hình chữ nhật | `icons/light-rectangle-icon.svg` | 45 × 45 |
| Mũi tên | `icons/light-arrow-icon.svg` | 45 × 45 |
| Elip / Circle | `icons/light-oval-icon.svg` | 45 × 45 |
| Đường thẳng | `icons/light-line-icon.svg` | 45 × 45 |
| OCR | `icons/ocr.svg` | 37 × 37 |
| Text | `icons/light-text-icon.svg` | 45 × 45 |
| Draw | `icons/light-draw-icon.svg` | 45 × 45 |
| Blur | `icons/light-blur-icon.svg` | 45 × 45 |
| Undo | `icons/light-undo-icon.svg` | 45 × 45 |
| Mở rộng nhóm | `icons/indicator-up-icon.svg`, `icons/indicator-down-icon.svg` | 15 × 11, 7 × 3 |

### 17.2 Thanh hành động (ảnh chụp, cỡ lớn)

| Nút | Tệp |
|---|---|
| Exit | `icons/light-cancel-icon.svg` |
| Forward | `icons/light-forward-icon.svg` |
| Send to My Cloud | `icons/light-truyenfile-icon.svg` |
| Save | `icons/light-save-icon.svg` |
| Copy | `icons/light-copy-icon.svg` |
| Done | `icons/light-done-icon.svg` |

### 17.3 Thanh hành động (bộ nhỏ, biểu tượng xám)

| Nút | Tệp |
|---|---|
| Exit | `icons/cancel-icon.svg` |
| Forward | `icons/share-icon.svg` |
| Send to My Cloud | `icons/truyenfile-icon.svg` |
| Save | `icons/save-icon.svg` |
| Copy | `icons/copy-icon.svg` |
| Done | `icons/done-icon.svg` |

### 17.4 Thanh công cụ chế độ chụp cuộn

| Nút | Tệp |
|---|---|
| Crop | `msc_icons/light-crop-icon.svg` |
| Zoom | `msc_icons/zoom-icon.svg` |
| Move | `msc_icons/move-icon.svg` |
| Text | `msc_icons/light-text-icon.svg` |
| Draw | `msc_icons/light-draw-icon.svg` |
| Blur | `msc_icons/light-blur-icon.svg` |
| Undo | `msc_icons/light-undo-icon.svg` |
| Hình chữ nhật | `icons/light-rectangle-icon.svg` |
| Mũi tên | `icons/light-arrow-icon.svg` |
| Elip | `icons/light-oval-icon.svg` |
| Đường thẳng | `icons/light-line-icon.svg` |
| Ô màu | `icons/color-opt-red.png`, `icons/color-opt-blue.png`, `icons/color-opt-yellow.png`, `icons/color-opt-black.png` |

### 17.5 Thanh đáy chế độ chụp cuộn

| Nút | Tệp |
|---|---|
| Type | `msc_icons/type-icon.svg` |
| Draw | `msc_icons/draw-icon.svg` |
| Arrow | `msc_icons/arrow-icon.svg` |
| Rectangle | `msc_icons/rectangle-icon.svg` |
| Oval | `msc_icons/oval-icon.svg` |
| Blur | `msc_icons/blur-icon.svg` |
| Move | `msc_icons/move-icon-mine.svg` |
| Undo | `msc_icons/undo.svg` |
| Redo | `msc_icons/redo.svg` |
| Crop | `msc_icons/crop-icon-mine.svg` |
| Done | `msc_cons/done-icon.svg` (tham chiếu lỗi, xem 17.9) |

### 17.6 Thanh đáy trình soạn (chụp cuộn)

| Nút | Tệp |
|---|---|
| Share | `msc_icons/share-icon.svg` |
| Copy | `msc_icons/copy-icon.svg` |
| Save | `msc_icons/save-icon.svg` |
| Done | `msc_icons/done-icon.svg` |

### 17.7 Thanh chọn vùng (chụp cuộn)

| Nút | Tệp |
|---|---|
| Crop | `icons/light-crop-icon.svg` |
| Draw | `icons/light-draw-icon.svg` |
| Exit | `icons/light-cancel-icon.svg` |

### 17.8 Khác

| Thành phần | Tệp |
|---|---|
| Kính lúp (biểu tượng) | `icons/zoom-in.svg` (24 × 24) |
| Nút Capture trên thanh chọn | `msc_icons/light-capture-icon.svg` (32 × 32) |
| Nút Crop trên thanh chọn | `msc_icons/crop-icon.svg` (24 × 24) |
| Nút chụp nhiều trang | `msc_icons/multi-capture-icon.svg` (24 × 24) |
| Bộ đếm/đồng hồ của nhóm tùy chọn | `icons/nut64x64.png` (78 × 78) |
| Nút Draw của hộp Learn | `icons/draw-icon.svg` |

### 17.9 Tham chiếu asset lỗi

| Tham chiếu trong mã | Tình trạng | Tệp thực tế |
|---|---|---|
| `:/msc_cons/done-icon.svg` | Thư mục `msc_cons` không tồn tại | `msc_icons/done-icon.svg` |
| `:/icons/draw-icon.png` | Tệp PNG không tồn tại | `icons/draw-icon.svg` |


# engine-probe

Chương trình thử, sẽ xóa: lõi dịch Python có thay được bằng Rust trên các gói của BabelDOC 0.8.2 không? Không có gì trong sản phẩm dùng nó.

## Dựng

    cargo build --release                      # ONNX Runtime nằm trong file chạy
    cargo build --release --features dynamic   # lấy ONNX Runtime từ ORT_DYLIB_PATH; cần cho Ubuntu 22.04

Cần font và model mà app đã tải: `~/.cache/babeldoc`, `~/.cache/twinlex/rapidocr`.

## Lệnh

| Lệnh | Việc |
| --- | --- |
| `translate NGUỒN.pdf RA BẢN_DỊCH.json [--provider cpu\|coreml] [--capture] [--as-before] [--layouts FILE]` | cả đường dịch trang chữ, bản dịch lấy từ bảng có sẵn |
| `layout NGUỒN.pdf RA [--provider ...]` | chỉ model bố cục: ảnh đầu vào, khung, thời gian |
| `read THƯ_MỤC_MODEL RA.json ẢNH...` | đọc chữ trong ảnh bằng PP-OCRv6 |
| `image-ops THƯ_MỤC` | làm lại các lệnh OpenCV mà `reference/images.py` đã ghi |
| `pdf-read NGUỒN.pdf RA.json`, `pdf-edit plan.json RA` | các việc đọc và sửa PDF |

## Đối chiếu với Python

`reference/` chạy bằng một môi trường uv riêng (babeldoc 0.8.2, rapidocr 3.10, pymupdf 1.28, pikepdf, pypdfium2, zstandard, filelock, pooch):
`translate.py` tạo kết quả Python, `compare.py` so từng bước, `compare_pdf.py` so PDF và ảnh trang, `layout.py` tách nguyên nhân lệch khung,
`images.py` và `compare_lines.py` cho chữ trong ảnh, `edits.py` cho việc sửa PDF. Cách dùng nằm ở đầu mỗi file.

Các bước dịch nằm trong crate `babeldoc-engine` của fork `nguyenhoanrv/BabelDOC`, nhánh `twinlex`; chương trình này chỉ thêm model bố cục, ảnh và
bảng dịch có sẵn. Fork sửa vài lỗi của BabelDOC nên kết quả khác Python 0.8.2 một cách cố ý:

- `--as-before` giữ cách đo ký tự cũ, để mọi bước trước khi dàn chữ và mọi `source_key` giống Python; dàn chữ vẫn không cắt từ.
- `cut_words.py` đếm từ bị cắt ở cuối dòng, `turned_text.py` đếm chữ xoay còn giữ được, `text_tables.py` so bảng ToUnicode.
- `cases.py` tạo một PDF có chữ bị hình che, chữ ẩn, trang xoay và mục lục.

## Chưa làm

Gọi AI thật, hủy giữa chừng từ bên ngoài, OCR trong đường dịch.

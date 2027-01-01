# Twinlex PDF trên Linux

Twinlex PDF hỗ trợ ứng dụng desktop Linux x86_64. Bản ARM64 hiện được cung cấp dưới dạng artifact của build; chưa được đưa vào cập nhật trong ứng dụng cho đến khi quy trình cập nhật được kiểm tra đầy đủ.

## Hệ thống hỗ trợ

- Kiến trúc: x86_64.
- glibc 2.35 trở lên (được dựng trên Ubuntu 22.04).
- Dùng được với Ubuntu 22.04 trở lên, Debian 12, Fedora 36 trở lên.
- Bản 0.4 trở về trước cần WebKitGTK 4.1. Các bản sau không cần, nhưng cần trình điều khiển đồ họa có Vulkan (gói `.deb` tự cài phần thư viện).

Bản Linux đã được kiểm tra trong máy ảo và bằng các bài kiểm tra tự động. Phản hồi từ máy thật Linux vẫn rất có ích.

## Cài đặt

- **AppImage**:

  ```bash
  chmod +x Twinlex.PDF_*_amd64.AppImage
  ./Twinlex.PDF_*_amd64.AppImage
  ```

  Cần FUSE 2 trên một số hệ thống. Ubuntu 24.04 có thể dùng gói `libfuse2t64`; Ubuntu 22.04 dùng `libfuse2`. Nếu không cài được FUSE, chạy:

  ```bash
  ./Twinlex.PDF_*_amd64.AppImage --appimage-extract-and-run
  ```

- **`.deb`**:

  ```bash
  sudo apt install ./Twinlex.PDF_*_amd64.deb
  ```

  Từ bản 0.4.6, gói `.deb` cập nhật được trong app: bấm nút cập nhật rồi gõ mật khẩu quản trị. Bản cũ hơn thì tải `.deb` mới và cài lại một lần.

## Cập nhật AppImage

AppImage có thể cập nhật trong ứng dụng, chỉ khi file còn nằm ở nơi ghi được và tên file vẫn trỏ tới bản AppImage đang chạy. Không chạy app từ thư mục `squashfs-root` đã giải nén rồi mong thư mục đó tự cập nhật.

## Giới hạn đã biết

- Bản 0.4 trở về trước: một số cấu hình Wayland và GPU NVIDIA có thể hiển thị cửa sổ trắng. Thử khởi động với:

  ```bash
  WEBKIT_DISABLE_DMABUF_RENDERER=1 ./Twinlex.PDF_*_amd64.AppImage
  ```

- Lần dịch đầu tiên cần mạng để tải phần nhận diện bố cục (75 MB), và tùy tài liệu là model OCR (31 MB) hoặc font tiếng Nhật (27 MB). Các file nằm trong `~/.cache/babeldoc` và `~/.cache/twinlex`, chỉ tải một lần.

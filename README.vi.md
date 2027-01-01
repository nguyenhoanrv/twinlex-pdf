# Twinlex PDF

[English](README.md) · **Tiếng Việt**

**Đọc PDF tiếng Anh và tiếng Nhật bằng tiếng Việt, đặt song song với bản gốc.** Bản dịch giữ nguyên bố cục, kể cả hai
cột, công thức, hình và bảng. Chạy trên macOS, Windows và Linux.

**[⬇ Tải bản mới nhất](https://github.com/nguyenhoanrv/twinlex-pdf/releases/latest)** · [Cài đặt](#cài-đặt) · [Bắt đầu dùng](#bắt-đầu-dùng) · [Dòng lệnh](#dòng-lệnh) · [Phát triển](#phát-triển)

https://github.com/user-attachments/assets/b25ef4f9-a1c3-4414-a1a1-d0774e05dbc5

<sub>Video 88 giây, phụ đề tiếng Việt, chỉ có nhạc. Bản dịch và các câu trả lời trong video được chuẩn bị sẵn, thanh tiến
trình được tua nhanh, bước đăng nhập được lược bớt.
Bài báo trong video: Christensen và cộng sự, [Direct Measurements of Smartphone Screen-Time](https://doi.org/10.1371/journal.pone.0165331),
PLOS ONE 2016, CC BY 4.0. Nhạc: "Happy Beats / Business Moves Vol. 1" của [Sascha Ende](https://ende.app),
[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/), đã cắt cho vừa video.</sub>

## Tính năng

- **Đọc song song**: bản gốc và bản dịch cuộn cùng nhau, có mục lục, tìm kiếm, tô sáng và ghi chú.
- **Giữ bố cục**: PDF bản dịch trình bày giống bản gốc.
- **Thuật ngữ nhất quán**: ứng dụng lập bảng thuật ngữ trước khi dịch, bạn sửa được bảng này.
- **Sửa bản dịch**: sửa đoạn bất kỳ rồi dựng lại PDF.
- **Sách dài**: dịch trước vài chương, phần còn lại dịch sau.
- **Bản scan và slide**: trang chỉ có ảnh được nhận dạng chữ (OCR) rồi dịch.
- **Hỏi AI**: hỏi về một đoạn hoặc cả cuốn sách, câu trả lời có dẫn số trang.
- **Riêng tư**: không cần tài khoản Twinlex, không có máy chủ Twinlex. Nội dung được gửi thẳng đến nhà cung cấp AI bạn chọn.

Ứng dụng miễn phí. Phần dịch chạy trên dịch vụ AI do bạn chọn, nên bạn cần có **API key** (trả tiền theo lượng dùng) hoặc
một **gói đang dùng sẵn** như ChatGPT hay Claude.

## Cài đặt

Tải file phù hợp với máy của bạn ở [bản phát hành mới nhất](https://github.com/nguyenhoanrv/twinlex-pdf/releases/latest).
Bạn không cần cài Python hay công cụ nào khác.

| Máy của bạn | File cần tải |
|---|---|
| Mac chip Apple (M1 trở lên), macOS 15 trở lên | `…_aarch64.dmg` |
| Windows 10 hoặc 11, 64-bit | `…_x64-setup.exe` |
| Ubuntu hoặc Debian, x86_64 | `…_amd64.deb` |
| Linux khác, x86_64 | `…_amd64.AppImage` |

Bộ cài chưa được ký số, nên trong lần mở đầu tiên hệ điều hành sẽ cảnh báo. Đây là điều bình thường.

### macOS

1. Mở file `.dmg`, kéo **Twinlex PDF** vào thư mục **Applications**.
2. Mở ứng dụng. macOS sẽ báo là không mở được.
3. Vào **System Settings > Privacy & Security**, kéo xuống, bấm **Open Anyway**, rồi bấm **Open** để xác nhận. Bạn chỉ
   cần làm một lần.

<details>
<summary>Cách khác: chạy một lệnh trong Terminal thay cho bước 3</summary>

```bash
xattr -dr com.apple.quarantine "/Applications/Twinlex PDF.app"
```

</details>

### Windows

1. Chạy file `…_x64-setup.exe`.
2. Khi hiện hộp "Windows protected your PC", bấm **More info**, rồi **Run anyway**.

Ứng dụng chỉ cài cho tài khoản của bạn, nên không cần quyền quản trị.

<details>
<summary>Cách khác: bỏ qua cảnh báo bằng PowerShell</summary>

Chạy lệnh này trước khi mở bộ cài (sửa đường dẫn nếu bạn lưu file ở chỗ khác):

```powershell
Unblock-File "$HOME\Downloads\Twinlex.PDF_*_x64-setup.exe"
```

</details>

### Linux

Cần glibc 2.35 trở lên (Ubuntu 22.04 trở lên, Debian 12, Fedora 36 trở lên). Bản 0.4 trở về trước cần thêm WebKitGTK 4.1, các bản sau
cần trình điều khiển đồ họa có Vulkan.

**Ubuntu / Debian (`.deb`)**

Chạy lệnh trong thư mục chứa file vừa tải; apt báo `Unsupported file` khi đường dẫn không trỏ tới file nào.

```bash
cd ~/Downloads
sudo apt install ./Twinlex.PDF_*_amd64.deb
```

Từ bản 0.4.6, bản `.deb` cập nhật được trong ứng dụng: bấm nút cập nhật rồi gõ mật khẩu quản trị. Bản cũ hơn thì bạn tải `.deb`
mới và cài lại một lần.

**Các bản phân phối khác (`.AppImage`)**

```bash
chmod +x Twinlex.PDF_*_amd64.AppImage
./Twinlex.PDF_*_amd64.AppImage
```

<details>
<summary>Xử lý sự cố trên Linux</summary>

- AppImage cần FUSE 2 (`sudo apt install libfuse2` trên Ubuntu 22.04, `libfuse2t64` trên 24.04). Nếu không có FUSE, thêm
  `--appimage-extract-and-run` vào lệnh.
- AppImage chỉ tự cập nhật được khi file cho phép ghi. Thư mục `squashfs-root` đã giải nén thì không bao giờ tự cập nhật.
- Cửa sổ trắng trơn ở bản 0.4 trở về trước (gặp trên một số máy dùng Wayland và NVIDIA): mở ứng dụng với `WEBKIT_DISABLE_DMABUF_RENDERER=1`.
- Bản Linux còn mới. Bản này đã được thử trên máy ảo và bằng kiểm thử tự động, nhưng chưa thử trên mọi môi trường desktop.

</details>

## Bắt đầu dùng

1. **Kết nối dịch vụ AI.** Ở màn hình chào, chọn gói bạn đang có hoặc API key, rồi chọn nhà cung cấp và model. Đăng nhập
   hoặc dán key, sau đó bấm **Lưu và kiểm tra**.
2. **Mở PDF.** Bấm **Mở PDF**, hoặc kéo thả file vào cửa sổ.
3. **Dịch.** Bấm **Dịch…** rồi chọn chương hoặc trang, hoặc để trống nếu muốn dịch cả tài liệu. Xem thời gian và chi phí
   ước tính rồi bắt đầu.
4. **Đọc.** Bản gốc và bản dịch hiện song song.

Cách cài đặt, sửa bản dịch, tô sáng và phím tắt được mô tả trong [docs/reader-app.md](docs/reader-app.md) (tiếng Anh).

## Tình trạng dự án

Dự án đang ở giai đoạn đầu. Ứng dụng đã được thử với hai bài báo khoa học (Attention Is All You Need, BERT) và một bản
scan mẫu, chưa thử với sách scan thật.

- Trên macOS, trang chỉ có ảnh (slide xuất ra ảnh, ảnh chụp) được vẽ lại bằng Apple Vision. Trong đánh giá mù, cả 9 trang
  slide đều cho kết quả tốt hơn cách đi qua OCR + BabelDOC, chi phí LLM bằng khoảng 0,56 đến 0,77 lần và thời gian tương
  đương (3 trang mất khoảng 45 đến 75 giây). Chữ nghiêng bị vẽ thành chữ thẳng, ký tự không có trong font Noto hiện thành
  ô vuông.
- Trang sách scan dày đặc chữ nhỏ vẫn đi qua OCR, vì cách vẽ lại cho kết quả kém hơn ở 3 trên 4 trang (đánh giá mù ngày
  20/11/2026).
- Trong các kiểu đăng nhập tài khoản, mới chỉ Claude và ChatGPT (thử sơ) được thử bằng tài khoản thật. Các kiểu còn lại
  mới thử với máy chủ giả.
- Một số đoạn bị thu nhỏ chữ; ở bản 0.4 trở về trước còn bị ngắt dòng giữa từ. Đây là hạn chế của BabelDOC (Noto Serif rộng hơn Times, và dòng bị
  ngắt theo từng ký tự), chỉnh prompt không khắc phục được.

---

Phần còn lại dành cho người dùng dòng lệnh và người phát triển.

## Dòng lệnh

Lệnh `twinlex` là phần lõi của ứng dụng, có thể dùng riêng trên macOS và Linux. Cần Python 3.12 hoặc 3.13 và
[uv](https://docs.astral.sh/uv/).

### Cài từ mã nguồn

```bash
uv tool install --from /path/to/twinlex/packages/core twinlex
```

Hoặc chạy ngay trong thư mục mã nguồn bằng `uv run twinlex ...`.

Lõi gọi mọi nhà cung cấp model qua một chương trình thứ hai là `twinlex-gateway`. Lệnh cài ở trên không kèm chương trình
này, nên bạn cần build nó một lần trong thư mục mã nguồn (cần Node và [Bun](https://bun.com/), xem
[docs/development.md](docs/development.md#setup)). Khi chạy bên ngoài thư mục mã nguồn, hãy chỉ cho lõi vị trí của nó:

```bash
npm install && npm run build --workspace @twinlex/gateway
export TWINLEX_GATEWAY=/path/to/twinlex/packages/gateway/dist/twinlex-gateway
```

OCR không cần cài thêm gì:

- Trang chỉ có ảnh dùng Apple Vision trên macOS (có sẵn) và RapidOCR trên hệ điều hành khác.
- PDF scan luôn được OCR bằng RapidOCR (không cần Tesseract hay chương trình nào khác).
- Lần dịch đầu cần mạng để tải model nhận diện bố cục (75 MB); khi cần thì tải thêm model OCR (31 MB) và font tiếng Nhật (27 MB).
  Mỗi phần chỉ tải một lần, xem [First downloads](docs/reader-app.md#first-downloads).
- `TWINLEX_IMAGE_OCR=vision|rapid` buộc dùng một bộ đọc trang ảnh cụ thể (ví dụ để thử RapidOCR trên Mac).

### Cấu hình

Chép `.env.example` thành `.env` trong thư mục bạn chạy lệnh, điền key của nhà cung cấp và chọn model. Tên model viết theo
dạng `<nhà cung cấp>/<model>`, ví dụ `openrouter/deepseek/deepseek-chat`, `anthropic/claude-sonnet-4-5`,
`gemini/gemini-2.5-pro`. Lệnh `twinlex catalog` liệt kê các nhà cung cấp. Mọi biến và tùy chọn dòng lệnh tương ứng có trong
[docs/cli.md](docs/cli.md#configuration). Ứng dụng không dùng file `.env` mà có màn hình Cài đặt riêng.

Key chỉ được đọc từ biến môi trường và từ `--env-file` (mặc định là `.env` trong thư mục hiện tại), không nạp file `.env`
nào khác. Key của mọi nhà cung cấp đều được che trong `run.log`, stderr và các sự kiện JSONL.

### Sử dụng

```bash
twinlex translate paper.pdf
```

Kết quả nằm trong `paper-vi/`, gồm `paper.vi.mono.pdf` (PDF tiếng Việt), bảng thuật ngữ đã dùng kèm lý do, nhật ký soát
bản dịch, sổ ghi các lần chạy, `run.log` và `result.json`. Từng file được mô tả trong
[docs/file-formats.md](docs/file-formats.md).

```bash
twinlex translate book.pdf --out book-vi --pages 21-42            # chương 1
twinlex translate book.pdf --out book-vi --pages 43-62 --append   # thêm chương 2 vào cùng bản dịch
twinlex check --env-file .env                                      # kiểm tra cấu hình và kết nối
```

Thời gian và chi phí được trình bày trong [docs/translation-runs.md](docs/translation-runs.md#typical-time-and-cost).

## Phát triển

Kho mã là một monorepo gồm lõi Python (`packages/core`), cổng model (`packages/gateway`), các schema dùng chung
(`packages/contracts`) và ứng dụng desktop (`apps/desktop`, Rust với GPUI Kit và MuPDF). Bộ máy dịch và dàn trang là
[pdf2zh_next](https://github.com/PDFMathTranslate/PDFMathTranslate-next) (BabelDOC), dự án này bổ sung lớp tiếng Việt.
Hãy bắt đầu từ [CONTRIBUTING.md](CONTRIBUTING.md) và [docs/development.md](docs/development.md). Tài liệu chi tiết được
viết bằng tiếng Anh.

| Trang | Nội dung |
|---|---|
| [docs/cli.md](docs/cli.md) | Biến cấu hình, mọi lệnh và tùy chọn, `--progress-json`, `assist`, `check`, `annotate` |
| [docs/translation-runs.md](docs/translation-runs.md) | Chạy tiếp sau khi lỗi, dịch sách dài theo phần, nguồn tiếng Nhật, thời gian và chi phí |
| [docs/file-formats.md](docs/file-formats.md) | Các file trong thư mục kết quả và các luồng dữ liệu, kèm link đến JSON Schema |
| [docs/reader-app.md](docs/reader-app.md) | Ứng dụng đọc: cài đặt, dùng gói sẵn có, thư viện, dịch, sửa, tô sáng, phím tắt, hạn chế |
| [docs/architecture.md](docs/architecture.md) | Các khối lõi, cổng model, desktop và contracts, các bước xử lý, luồng dữ liệu, chỗ dành cho đồng bộ |
| [docs/development.md](docs/development.md) | Lệnh Turbo, kiểm thử, golden, lint và typecheck, sinh mã, build lõi và bộ cài, quy ước |
| [CONTRIBUTING.md](CONTRIBUTING.md) | Cách dựng môi trường phát triển và gửi đóng góp |
| [SECURITY.md](SECURITY.md) | Cách báo lỗ hổng bảo mật |
| [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md) | Quy tắc ứng xử cộng đồng |
| [apps/desktop/README.md](apps/desktop/README.md) | Cấu trúc mã của ứng dụng, các lệnh, giao tiếp với lõi, bảo mật |
| [packages/gateway/README.md](packages/gateway/README.md) | Cổng model: lệnh, giao diện HTTP, lỗi, bảng nhà cung cấp |
| [packages/contracts/README.md](packages/contracts/README.md) | Các JSON Schema và cách sinh kiểu dữ liệu từ chúng |

## Giấy phép

AGPL-3.0-or-later (xem `LICENSE`), vì BabelDOC dùng AGPL. Giấy phép này áp dụng cho lõi Python, cổng model và ứng dụng trong
`apps/desktop/`. Giấy phép của các phần mềm nằm trong file thực thi của cổng model, kèm toàn văn LGPL của những thư viện mà
Bun liên kết, được phát hành cùng nó trong `THIRD-PARTY-LICENSES.txt`.

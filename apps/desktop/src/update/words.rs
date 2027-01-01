//! What the user reads about an update: errors in plain words, the short part of the notes.

pub const RELEASES: &str = "https://github.com/nguyenhoanrv/twinlex-pdf/releases/latest";

pub const BY_HAND: &str = "Bản cài này không tự cập nhật. Hãy tải bản mới ở trang Releases rồi cài lại.";
pub const MISPLACED: &str = "App đang chạy từ file cài đặt hoặc một nơi chỉ đọc nên không tự cập nhật được. Hãy thoát app, kéo Twinlex PDF vào thư mục \
                             Applications rồi mở lại từ đó.";

/// Looked for in the error, in this order.
const CAUSES: [(&[&str], &str); 5] = [
    (&["signature", "public key"], "Gói cập nhật không khớp chữ ký của nhà phát hành nên app không cài."),
    (&["no space left", "os error 28"], "Ổ đĩa không đủ chỗ trống. Hãy dọn bớt rồi thử lại."),
    (
        &["failed to install .deb"],
        "Chưa cài được gói .deb: có thể hộp hỏi mật khẩu đã bị đóng, hoặc bản mới cần thư viện mà máy chưa có. Hãy thử lại, hoặc tải bản mới rồi cài \
         bằng `sudo apt install`.",
    ),
    (
        &["permission denied", "not permitted", "read-only", "failed to move the new app"],
        "App không có quyền ghi vào thư mục đang cài. Hãy thử lại, hoặc tải bản mới rồi cài thủ công.",
    ),
    (
        &["error sending request", "error decoding response", "request or response body", "connect", "timed out", "dns", "status"],
        "Mất kết nối tới máy chủ cập nhật. Hãy kiểm tra mạng rồi thử lại.",
    ),
];

pub fn plain(error: &str) -> &'static str {
    let error = error.to_lowercase();
    let known = CAUSES.iter().find(|(words, _)| words.iter().any(|word| error.contains(word)));
    known.map_or("Có lỗi ngoài dự kiến. Hãy thử lại, hoặc tải bản mới rồi cài thủ công.", |(_, text)| text)
}

/// The part above the heading "Chi tiết", and the one under it. Without that heading everything is the short part.
pub fn parts(notes: &str) -> (&str, Option<&str>) {
    let mut at = 0;
    for line in notes.split_inclusive('\n') {
        let heading = line.trim_end().strip_prefix("###").map(str::trim);
        if heading.is_some_and(|heading| heading.eq_ignore_ascii_case("Chi tiết")) {
            let (short, more) = (notes[..at].trim(), notes[at + line.len()..].trim());
            return if short.is_empty() { (more, None) } else { (short, Some(more).filter(|more| !more.is_empty())) };
        }
        at += line.len();
    }
    (notes.trim(), None)
}

pub fn megabytes(bytes: u64) -> String {
    format!("{} MB", (bytes as f64 / 1_048_576.0).round())
}

pub fn percent(done: u64, total: Option<u64>) -> Option<u64> {
    total.filter(|total| *total > 0).map(|total| (done * 100 / total).min(100))
}

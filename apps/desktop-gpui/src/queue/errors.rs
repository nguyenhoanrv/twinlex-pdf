//! Why a job stopped, and what to do about it.

use std::sync::LazyLock;

use regex::Regex;

use super::jobs::{Job, Phase};
use crate::translate::plans::{account_of, plan_of};

/// What helps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fix {
    Settings,
    Retry,
    /// The core or its gateway is broken.
    Core,
    /// The quota or the money is used up: waiting, paying or another model.
    Limit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Explanation {
    pub title: String,
    pub hint: String,
    pub fix: Fix,
    /// Calls to the model failed and the core kept what it had: the button goes on instead of trying again.
    pub resume: bool,
}

fn explained(title: impl Into<String>, hint: impl Into<String>, fix: Fix) -> Explanation {
    Explanation { title: title.into(), hint: hint.into(), fix, resume: false }
}

const RATE_LIMIT: &str = "Nhà cung cấp đang giới hạn số lần gọi";

/// By the code of the core. `None` for a code without words of its own.
fn by_code(code: &str, model: Option<&str>) -> Option<Explanation> {
    let plan = plan_of(model).map(|plan| plan.name);
    let or_other_model = "hoặc đổi model để dịch phần còn lại.";
    let resumed = |title: String, hint: String, fix| Some(Explanation { resume: true, ..explained(title, hint, fix) });
    let plain = |title: &str, hint: &str, fix| Some(explained(title, hint, fix));
    match code {
        "auth" => match account_of(model) {
            Some(account) => resumed(
                format!("Đã mất đăng nhập {account}"),
                "Đăng nhập lại trong Cài đặt rồi bấm Dịch tiếp. Phần đã dịch được giữ lại.".into(),
                Fix::Settings,
            ),
            None => resumed("Key bị từ chối".into(), "Key sai hoặc đã bị thu hồi. Sửa key trong Cài đặt rồi bấm Dịch tiếp.".into(), Fix::Settings),
        },
        "plan_limit" => resumed(
            plan.map_or("Gói đang dùng đã hết lượt".into(), |plan| format!("Gói {plan} đã hết lượt")),
            format!("Phần đã dịch được giữ lại. Đợi gói có lượt mới rồi bấm Dịch tiếp, {or_other_model}"),
            Fix::Limit,
        ),
        "billing" => match plan {
            Some(plan) => resumed(
                format!("Gói {plan} đòi trả thêm tiền"),
                format!("Phần đã dịch được giữ lại. Xem lại mức dùng của gói rồi bấm Dịch tiếp, {or_other_model}"),
                Fix::Limit,
            ),
            None => resumed(
                "Tài khoản hết tiền".into(),
                format!("Phần đã dịch được giữ lại. Nạp thêm tiền ở nhà cung cấp rồi bấm Dịch tiếp, {or_other_model}"),
                Fix::Limit,
            ),
        },
        "gateway" => resumed(
            "Cổng model không chạy được".into(),
            "Kiểm tra lõi twinlex trong Cài đặt hoặc cài lại ứng dụng, rồi bấm Dịch tiếp.".into(),
            Fix::Core,
        ),
        "rate_limit" => resumed(
            RATE_LIMIT.into(),
            "Còn đoạn chưa dịch được. Phần đã dịch được giữ lại: đợi vài phút rồi bấm Dịch tiếp để dịch phần còn thiếu.".into(),
            Fix::Retry,
        ),
        "network" => resumed(
            "Không gọi được nhà cung cấp".into(),
            "Mất mạng hoặc nhà cung cấp đang gặp sự cố, nên còn đoạn chưa dịch được. Phần đã dịch được giữ lại: kiểm tra mạng rồi bấm Dịch tiếp để dịch phần còn thiếu.".into(),
            Fix::Retry,
        ),
        "internal" => resumed(
            "Lượt gọi model bị lỗi".into(),
            "Còn đoạn chưa dịch được. Phần đã dịch được giữ lại: bấm Dịch tiếp để dịch phần còn thiếu, hoặc xem nhật ký để biết chi tiết.".into(),
            Fix::Retry,
        ),
        "truncated" => plain(
            "Model trả lời bị cắt ngang",
            "Model không viết hết được câu trả lời trong giới hạn độ dài của nó, nên không đoạn nào dùng được. Đổi model trong Cài đặt rồi dịch lại tài liệu.",
            Fix::Settings,
        ),
        "pdf_password" => plain(
            "PDF có mật khẩu",
            "Mở file bằng trình đọc PDF, gỡ mật khẩu (lưu bản không khóa), rồi thêm lại bản đó.",
            Fix::Retry,
        ),
        "pdf_broken" => plain(
            "File PDF bị hỏng",
            "Không đọc được file. Tải lại file, hoặc mở bằng trình đọc PDF rồi lưu thành bản mới và thêm lại.",
            Fix::Retry,
        ),
        "pdf_translated" => plain("File này đã là bản dịch", "Hãy thêm file gốc chưa dịch.", Fix::Retry),
        "disk_full" => plain(
            "Ổ đĩa đã đầy",
            "Giải phóng thêm dung lượng rồi bấm Thử lại. Phần đã dịch và đã lưu trước đó không phải dịch lại.",
            Fix::Retry,
        ),
        "asset_download" => plain(
            "Chưa tải được phần cần cho lần dịch đầu",
            "Kiểm tra mạng rồi bấm Thử lại. Lượt này chưa tốn tiền gọi AI.",
            Fix::Retry,
        ),
        "file_access" => plain(
            "Không đọc hoặc ghi được file",
            "Đóng chương trình đang mở file này hoặc bản dịch của nó, kiểm tra quyền của thư mục, rồi bấm Thử lại.",
            Fix::Retry,
        ),
        "bad_request" => plain(
            "Model từ chối yêu cầu",
            "Tên model có thể sai, hoặc model không dịch được văn bản. Đổi model trong Cài đặt rồi dịch lại tài liệu.",
            Fix::Settings,
        ),
        _ => None,
    }
}

/// For errors without a code: the job could not start, or the message quotes the provider. The first row that matches counts.
static BY_MESSAGE: LazyLock<Vec<(Regex, Explanation)>> = LazyLock::new(|| {
    let row = |pattern: &str, title: &str, hint: &str, fix| (Regex::new(&format!("(?i){pattern}")).unwrap(), explained(title, hint, fix));
    vec![
        row("chưa đăng nhập|phiên đăng nhập .*hết hạn", "Chưa đăng nhập tài khoản", "Đăng nhập trong Cài đặt rồi bấm Thử lại.", Fix::Settings),
        row(
            r"thiếu key|chưa lưu key|chưa nhập (api key|đủ thông tin)|chưa chọn ai để dịch|missing.*api[_ ]?key|api[_ ]?key.*(not set|missing)",
            "Thiếu key của nhà cung cấp",
            "Nhập key trong Cài đặt rồi bấm Thử lại.",
            Fix::Settings,
        ),
        row(
            r"\b401\b|invalid.*api.?key|unauthori[sz]ed",
            "Key bị từ chối",
            "Key sai hoặc đã bị thu hồi. Sửa key trong Cài đặt rồi bấm Thử lại.",
            Fix::Settings,
        ),
        row(
            r"\b402\b|insufficient.*(credit|quota|fund)|payment required",
            "Tài khoản hết hạn mức",
            "Nạp thêm tiền hoặc đổi key ở nhà cung cấp rồi bấm Thử lại. Phần đã dịch được giữ lại.",
            Fix::Settings,
        ),
        row(r"\b429\b|rate.?limit|too many requests", RATE_LIMIT, "Đợi vài phút rồi bấm Thử lại. Phần đã dịch được giữ lại.", Fix::Retry),
        row(
            "connection (refused|reset|error)|timed? ?out|network|getaddrinfo|name resolution|ENOTFOUND|ECONNREFUSED",
            "Mất kết nối tới nhà cung cấp",
            "Kiểm tra mạng rồi bấm Thử lại. Phần đã dịch được giữ lại.",
            Fix::Retry,
        ),
        row(
            "không tìm thấy lõi|lõi dịch đã thoát bất ngờ|không chạy được lõi|No such file or directory|failed to spawn",
            "Lõi dịch không chạy được",
            "Kiểm tra lõi twinlex trong Cài đặt rồi bấm Thử lại.",
            Fix::Core,
        ),
    ]
});

/// For a job that failed or was stopped.
pub fn explain(job: &Job) -> Explanation {
    let Some(failure) = job.failure() else {
        return explained("Đã dừng", "Bấm Thử lại để dịch tiếp; phần đã dịch được giữ lại nên không phải trả tiền lại.", Fix::Retry);
    };
    let by_message = || BY_MESSAGE.iter().find(|(pattern, _)| pattern.is_match(&failure.message)).map(|(_, explanation)| explanation.clone());
    failure
        .code
        .as_deref()
        .and_then(|code| by_code(code, job.order.options.model.as_deref()))
        .or_else(by_message)
        .unwrap_or_else(|| explained("Lỗi khi dịch", "Xem nhật ký để biết chi tiết, rồi bấm Thử lại.", Fix::Retry))
}

/// The model of the settings, when a failed job can go on with it instead of its own.
pub fn other_model<'a>(job: &Job, chosen: &'a str) -> Option<&'a str> {
    let why = explain(job);
    let chosen = chosen.trim();
    // Without the gateway no model can be called.
    let can = matches!(job.phase, Phase::Failed(_)) && why.resume && why.fix != Fix::Core;
    (can && !chosen.is_empty() && job.order.options.model.as_deref() != Some(chosen)).then_some(chosen)
}

// Words of the update flow: errors said plainly, the short part of the release notes, the download size.

export const RELEASES_URL = "https://github.com/nguyenhoanrv/twinlex-pdf/releases/latest";

/** What this install can do (Rust `update_support`); "supportedDeb" also updates itself, after an administrator password. */
export type UpdateSupport = "supported" | "supportedDeb" | "notSelfUpdating" | "moveToApplications";

export type UnsupportedReason = Exclude<UpdateSupport, "supported" | "supportedDeb">;

export const UNSUPPORTED_TEXT: Record<UnsupportedReason, string> = {
  notSelfUpdating: "Bản cài này không tự cập nhật. Hãy tải bản mới ở trang Releases rồi cài lại.",
  moveToApplications:
    "App đang chạy từ file cài đặt hoặc một nơi chỉ đọc nên không tự cập nhật được. Hãy thoát app, kéo Twinlex PDF vào thư mục Applications rồi mở lại từ đó.",
};

export interface UpdateProblem {
  message: string;
  /** The original error, for a bug report. */
  detail: string;
}

/** The plugin finds no manifest entry for this package type (a build with no updater artifact). */
export const isMissingTarget = (error: unknown): boolean =>
  /TargetsNotFound|platform.*was not found|None of the fallback platforms/i.test(String(error));

const CAUSES: [RegExp, string][] = [
  [/signature|minisign|signed version|public key|base64/i, "Gói cập nhật không khớp chữ ký của nhà phát hành nên app không cài."],
  [/no space left|not enough space|os error (28|112)\b/i, "Ổ đĩa không đủ chỗ trống. Hãy dọn bớt rồi thử lại."],
  // Linux `.deb`: a closed password box and a failed `dpkg -i` give the same error.
  [
    /failed to install (\.deb )?package|authentication failed or was cancelled/i,
    "Chưa cài được gói .deb: có thể hộp hỏi mật khẩu đã bị đóng, hoặc bản mới cần thư viện mà máy chưa có. Hãy thử lại, hoặc tải bản mới rồi cài bằng `sudo apt install`.",
  ],
  [
    /permission denied|access is denied|read-only|os error (1|5|13|30)\b|failed to move the new app|authentication failed/i,
    "App không có quyền ghi vào thư mục đang cài. Hãy thử lại, hoặc tải bản mới rồi cài thủ công.",
  ],
  [
    /error sending request|error decoding response|request or response body|connection|timed? ?out|dns|network|offline|status:/i,
    "Mất kết nối tới máy chủ cập nhật. Hãy kiểm tra mạng rồi thử lại.",
  ],
];

export function describeProblem(error: unknown): UpdateProblem {
  const detail = error instanceof Error ? error.message : String(error);
  const known = CAUSES.find(([pattern]) => pattern.test(detail));
  return { message: known?.[1] ?? "Có lỗi ngoài dự kiến. Hãy thử lại, hoặc tải bản mới rồi cài thủ công.", detail };
}

/** Release notes: what stands before the `### Chi tiết` heading is the short part; without that heading everything is. */
export function splitNotes(notes: string): { short: string; more: string | null } {
  const at = /^###[ \t]+Chi tiết[ \t]*$/im.exec(notes);
  if (!at) return { short: notes.trim(), more: null };
  const short = notes.slice(0, at.index).trim();
  const more = notes.slice(at.index + at[0].length).trim();
  return short ? { short, more: more || null } : { short: more, more: null };
}

/** Manifest key of the package this system downloads. */
function targetKey(platform: string, deb: boolean): string {
  if (/mac/i.test(platform)) return "darwin-aarch64";
  if (/win/i.test(platform)) return "windows-x86_64";
  return deb ? "linux-x86_64-deb" : "linux-x86_64-appimage";
}

/** Size in bytes that `tools/release-check.py` adds to each manifest entry; null for a release without it. */
export function downloadSize(rawJson: unknown, platform: string = navigator.platform || navigator.userAgent, deb = false): number | null {
  const platforms = (rawJson as { platforms?: Record<string, { size?: unknown }> } | null | undefined)?.platforms;
  const size = platforms?.[targetKey(platform, deb)]?.size;
  return typeof size === "number" && size > 0 ? size : null;
}

export const megabytes = (bytes: number): string => `${Math.round(bytes / (1024 * 1024))} MB`;

/** Whole percent of a download, null while the total is unknown. */
export const percentOf = (downloaded: number, total: number | null): number | null =>
  total ? Math.min(100, Math.floor((downloaded / total) * 100)) : null;

// The page the browser shows when a sign-in comes back. scripts/build.ts puts this module in the place of pi-ai's `utils/oauth-page`, which has
// Pi's logo and English text, so it has the same exports; pi-ai's sign-ins call them with English messages.
import logo from "../../../apps/desktop/src-tauri/icons/128x128.png";
import { redactSignIn } from "./redact.ts";

const APP = "Twinlex PDF";
const MAX_DETAILS = 300;

/** pi-ai's messages. One that is missing here, after an update of pi-ai, only loses its detail: the heading already says how it went. */
const MESSAGES: [RegExp, string][] = [
  [/^Signed in to (.+)\. You may now close this page\.$/, `Đã kết nối tài khoản $1. Bạn có thể đóng trang này và quay lại ${APP}.`],
  [/^(.+) authorization failed\.$/, "$1 chưa cho phép đăng nhập."],
  [/^(.+) sign-in failed\.$/, "Chưa đăng nhập được $1."],
  [/^Missing authorization code\.$/, "Địa chỉ này thiếu mã đăng nhập."],
  [/^State mismatch\.$/, "Địa chỉ này không thuộc lần đăng nhập đang chờ."],
  [/^This sign-in has already been handled\.$/, "Lần đăng nhập này đã xong."],
  [/^Callback route not found\.$/, "Không có trang này."],
];

function translate(message: string, otherwise: string): string {
  const known = MESSAGES.find(([pattern]) => pattern.test(message));
  return known ? message.replace(known[0], known[1]) : otherwise;
}

export const OAUTH_PAGE_STYLE = `
    :root { color-scheme: light dark; --text: #18181b; --dim: #52525b; --page: #fafafa; }
    @media (prefers-color-scheme: dark) { :root { --text: #fafafa; --dim: #a1a1aa; --page: #09090b; } }
    body {
      margin: 0; min-height: 100vh; box-sizing: border-box; padding: 24px; display: grid; place-items: center; text-align: center;
      background: var(--page); color: var(--text); font-family: system-ui, -apple-system, "Segoe UI", Roboto, "Noto Sans", sans-serif;
    }
    main { max-width: 560px; }
    img { width: 72px; height: 72px; margin-bottom: 16px; }
    h1 { margin: 0 0 10px; font-size: 28px; line-height: 1.25; font-weight: 650; }
    p { margin: 0; line-height: 1.7; font-size: 15px; color: var(--dim); }
    .details { margin-top: 16px; font-size: 13px; overflow-wrap: anywhere; }
  `;

export interface OAuthPageOptions {
  title: string;
  heading: string;
  message: string;
  details?: string;
}

export function oauthPageHtml({ title, heading, message, details }: OAuthPageOptions): string {
  const text = Bun.escapeHTML;
  return `<!doctype html>
<html lang="vi">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>${text(title)}</title>
  <style>${OAUTH_PAGE_STYLE}</style>
</head>
<body>
  <main>
    <img src="${logo}" alt="${APP}">
    <h1>${text(heading)}</h1>
    <p>${text(message)}</p>
    ${details ? `<p class="details">${text(details)}</p>` : ""}
  </main>
</body>
</html>`;
}

export function oauthSuccessHtml(message: string): string {
  const heading = "Đăng nhập thành công";
  return oauthPageHtml({
    title: `${heading} – ${APP}`,
    heading,
    message: translate(message, `Bạn có thể đóng trang này và quay lại ${APP}.`),
  });
}

export function oauthErrorHtml(message: string, details?: string): string {
  const heading = "Chưa đăng nhập được";
  return oauthPageHtml({
    title: `${heading} – ${APP}`,
    heading,
    message: translate(message, `Hãy quay lại ${APP} và thử lại.`),
    // pi-ai passes on whole answers of the token server here.
    ...(details && { details: redactSignIn(details).slice(0, MAX_DETAILS) }),
  });
}

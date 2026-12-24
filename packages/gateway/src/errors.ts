// Turns every failure into one of a few stable codes, so the core decides by code and never by a provider's wording.
import { redact } from "./redact.ts";

/**
 * `auth`, `plan_limit` and `billing` stop a whole run; `rate_limit` and `network` are worth another try; `bad_request` fails for this request
 * only. `gateway_token` and `internal` mean the caller or the gateway is wrong, not the provider.
 */
export type ErrorCode = "auth" | "plan_limit" | "rate_limit" | "billing" | "network" | "bad_request" | "gateway_token" | "internal";

const HTTP_STATUS: Record<ErrorCode, number> = {
  auth: 401,
  plan_limit: 402,
  rate_limit: 429,
  billing: 402,
  network: 502,
  bad_request: 400,
  gateway_token: 401,
  internal: 500,
};
const MAX_MESSAGE = 500;

export interface ErrorBody {
  error: { code: ErrorCode; type: ErrorCode; message: string; retry_after: number | null; upstream_status: number | null };
}

export class GatewayError extends Error {
  readonly code: ErrorCode;
  /** Seconds the provider asked to wait. */
  readonly retryAfter: number | undefined;
  readonly upstreamStatus: number | undefined;

  constructor(code: ErrorCode, message: string, more: { retryAfter?: number; upstreamStatus?: number } = {}) {
    super(message);
    this.name = "GatewayError";
    this.code = code;
    this.retryAfter = more.retryAfter;
    this.upstreamStatus = more.upstreamStatus;
  }

  get httpStatus(): number {
    return HTTP_STATUS[this.code];
  }

  toBody(): ErrorBody {
    const { code, message, retryAfter, upstreamStatus } = this;
    return { error: { code, type: code, message, retry_after: retryAfter ?? null, upstream_status: upstreamStatus ?? null } };
  }
}

export function toGatewayError(error: unknown): GatewayError {
  if (error instanceof GatewayError) return error;
  return new GatewayError("internal", redact(error instanceof Error ? error.message : String(error)).slice(0, MAX_MESSAGE));
}

/** What is known about a failed provider call. */
export interface ProviderFailure {
  message: string;
  /** Status and headers of the provider's last HTTP response, when there was one. */
  response?: { status: number; headers: Record<string, string> };
  /** The call used a subscription: running out of quota is then `plan_limit`, not `billing`. */
  plan: boolean;
  secrets: Iterable<string>;
}

const TEMPORARY = /subscription_sharing_(?:usage|user)_unavailable/i;
const PLAN_LIMIT =
  /subscription_sharing_(?:\w+_)?usage_limit_exceeded|subscription_sharing_user_not_eligible|(?:Go|Free)UsageLimitError|usage limit (?:has been )?reached|reached (?:your|the) [\w -]*usage limit|"code"\s*:\s*"?1308(?!\d)/i;
/** A Claude plan refuses the call unless the user buys "extra usage", as HTTP 400 or 429. */
const EXTRA_USAGE = /out of extra usage|extra usage is required|draw from (?:your )?extra usage/i;
const OUT_OF_MONEY =
  /insufficient_quota|insufficient[\w ]*(?:balance|credit|funds)|credit balance is too low|billing_(?:hard_limit|not_active)|out of (?:credits|budget)|requires more credits|can only afford|payment required/i;
/** A daily limit counts as used up, unless the provider asks for a wait the core sits out (its retries cover about a minute). */
const DAILY_LIMIT = /per[-_ ]?day/i;
const SHORT_WAIT_S = 60;
const BAD_KEY =
  /api[ _-]?key not valid|API_KEY_INVALID|(?:incorrect|invalid|missing)[\w ]*api[ _-]?key|invalid_api_key|authentication_error|subscription_sharing_invalid_user|chatpass_v2_\w+|no api key for provider/i;
const REFUSED_CONTENT = /moderation|flagged|content_filter|content[ _]policy/i;
const THROTTLED = /rate.?limit|too many requests|throttling|resource.?exhausted/i;
const WRONG_REQUEST =
  /context[ _]length|context window|too many tokens|token limit exceeded|prompt is too long|invalid_request_error|validation error|requires a (?:project|location)|subscription_sharing_(?:unsupported_capability|route_not_supported)|base URL is required/i;
// "OpenAI API error (429): …", "429: …", or a status inside a JSON body. A stream that began with 200 fails only in its text.
const STATUS_IN_TEXT = /^[^{]{0,60}\((\d{3})\):|^(\d{3})(?::|\s)|"(?:code|status|status_code)"\s*:\s*"?([45]\d\d)(?!\d)/;

function statusOf({ response, message }: ProviderFailure): number | undefined {
  if (response && response.status >= 400) return response.status;
  const found = STATUS_IN_TEXT.exec(message);
  const status = Number(found?.[1] ?? found?.[2] ?? found?.[3]);
  return status >= 400 && status < 600 ? status : undefined;
}

function retryAfterOf({ response, message }: ProviderFailure): number | undefined {
  const headers = response?.headers ?? {};
  const ms = Number.parseFloat(headers["retry-after-ms"] ?? "");
  if (Number.isFinite(ms)) return Math.max(0, ms / 1000);
  const header = headers["retry-after"];
  if (header) {
    const seconds = Number(header);
    const wait = Number.isFinite(seconds) ? seconds : (Date.parse(header) - Date.now()) / 1000;
    if (Number.isFinite(wait)) return Math.max(0, Math.ceil(wait));
  }
  // Google: `"retryDelay": "22s"`, "Please retry in 22.5s"; OpenAI: "Please try again in 8.64s", "… in 864ms" (longer: "… in 7m12s")
  const text = /retryDelay\W+([\d.]+)(m?s)|(?:retry|try again) (?:in|after) ([\d.]+) ?(m?s)/i.exec(message);
  if (!text) return undefined;
  const wait = Number(text[1] ?? text[3]);
  return Math.ceil((text[2] ?? text[4])?.toLowerCase() === "ms" ? wait / 1000 : wait);
}

function codeOf({ message, plan, response }: ProviderFailure, status: number | undefined, retryAfter: number | undefined): ErrorCode {
  if (TEMPORARY.test(message)) return "network";
  if (EXTRA_USAGE.test(message)) return "billing";
  if (PLAN_LIMIT.test(message)) return "plan_limit";
  // Claude: a 429 with this header means the plan's 5-hour or weekly limit; without it, only too many calls at once.
  if (plan && status === 429 && response?.headers["anthropic-ratelimit-unified-status"] === "rejected") return "plan_limit";
  if (status === 408 || status === 409 || status === 425 || (status !== undefined && status >= 500)) return "network";
  const soonOver = status === 429 && retryAfter !== undefined && retryAfter <= SHORT_WAIT_S;
  if (status === 402 || OUT_OF_MONEY.test(message) || (DAILY_LIMIT.test(message) && !soonOver)) return plan ? "plan_limit" : "billing";
  if (status === 401 || BAD_KEY.test(message)) return "auth";
  if (REFUSED_CONTENT.test(message)) return "bad_request";
  if (status === 403) return "auth";
  if (status === 429 || (status === undefined && THROTTLED.test(message))) return "rate_limit";
  if (status !== undefined || WRONG_REQUEST.test(message)) return "bad_request";
  return "network";
}

export function classifyProviderFailure(failure: ProviderFailure): GatewayError {
  const status = statusOf(failure);
  const retryAfter = retryAfterOf(failure);
  const message = redact(failure.message, failure.secrets).trim().slice(0, MAX_MESSAGE);
  return new GatewayError(codeOf(failure, status, retryAfter), message || "nhà cung cấp trả lỗi không có nội dung", {
    retryAfter,
    upstreamStatus: status,
  });
}

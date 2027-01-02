# @twinlex/gateway

`twinlex-gateway` is one local executable that calls every model provider. The core talks to it over HTTP in OpenAI's format; the app runs its
`login`, `logout`, `accounts` and `catalog` commands. It is built on [pi-ai](https://github.com/earendil-works/pi) (pinned to an exact version;
only this package may import it) and compiled with Bun (version in `.bun-version`).

```
npm run build --workspace @twinlex/gateway      # dist/twinlex-gateway[.exe] for this machine
npm run build --workspace @twinlex/gateway -- --target bun-linux-x64-baseline --outfile out/twinlex-gateway
npm test --workspace @twinlex/gateway           # builds, then tests the executable against a fake internet; needs openssl
```

Targets: `bun-darwin-arm64`, `bun-windows-x64-baseline`, `bun-linux-x64-baseline`, `bun-linux-arm64`.

Every command writes JSON to stdout, one object per line. Exit codes: 0 done, 1 failed (the reason is on stdout), 2 wrong usage (on stderr).

## Environment

The gateway deletes every variable it does not know, so cloud credentials that happen to be on the machine are never used. It reads no `.env`.

| Variable | Meaning |
|---|---|
| `TWINLEX_GATEWAY_ENV` | Comma-separated names of the provider variables to keep, for example `OPENAI_API_KEY` or `AWS_PROFILE,AWS_REGION`. **A provider variable that is not named here is ignored.** The possible names are the `fields` in `catalog`. |
| (the variables named above) | Keys and settings of the providers |
| `TWINLEX_CUSTOM_API_KEY` | Key of the self-chosen server; no other key is ever sent there. Need not be named above |
| `TWINLEX_PROVIDER_SORT` | OpenRouter's choice of host: `throughput` (when unset), `latency`, `price`, or `default`/empty to leave it to OpenRouter |
| `TWINLEX_ACCOUNTS_FILE` | The token file. Default: `$XDG_CONFIG_HOME` or `~/.config`, then `twinlex/accounts.json`; on Windows `%LOCALAPPDATA%\twinlex\accounts.json` |
| `TWINLEX_GATEWAY_TIMEOUT_S` | Seconds without any sign from the provider before a call is given up; default 600 |
| `HTTPS_PROXY`, `NO_PROXY`, `NODE_EXTRA_CA_CERTS`, … | Used for calls to providers; a model server on this machine is always called without the proxy |

Pass keys only through the environment, never as arguments.

## `serve`

Listens on `127.0.0.1` at a free port and prints one line:

```json
{"port": 52011, "token": "…"}
```

Keep its stdin open: it exits when stdin closes. Requests need `Authorization: Bearer <token>`. The client must not send them through a proxy
(ignore `HTTP_PROXY` for `127.0.0.1`), and needs a read timeout longer than `TWINLEX_GATEWAY_TIMEOUT_S`. Hanging up cancels the provider's call.
The gateway never retries; the caller does.

### `POST /v1/chat/completions`

| Field | |
|---|---|
| `model` | `<prefix>/<model>`, see below |
| `messages` | Roles `system`/`developer` (merged into one system prompt), `user`, `assistant`; `content` is a string or a list of `{type: "text", text}` |
| `stream` | `true` for SSE |
| `temperature`, `top_p` | Optional. Left out for models that refuse them |
| `max_tokens` or `max_completion_tokens` | Optional. Without it no limit is sent, except to APIs that demand one (Anthropic) |
| `base_url` | The self-chosen server, an OpenAI-compatible URL that usually ends in `/v1` |

Other fields are ignored. Reasoning runs at the lowest level the model allows, and its text is not returned.

The prefix alone decides who pays; there is no fallback from one to another:

- A provider's prefix (`openai/`, `anthropic/`, `gemini/`, `openrouter/`, …) uses its API key. The spellings of older configurations
  (`together_ai/`, `bedrock/`, …) work too, and a name without a slash is OpenAI's.
- An account's prefix (`claude/`, `chatgpt/`, `openrouter-account/`, `kimi-code/`, `meta-muse/`, `supergrok/`) uses the sign-in.
- `other/`, or any provider prefix together with `base_url`, goes to that server.

A model the catalog does not know is still called, with unknown cost.

Response without `stream`:

```json
{
  "id": "chatcmpl-…", "object": "chat.completion", "created": 1798095851, "model": "openrouter/deepseek/deepseek-chat",
  "choices": [{"index": 0, "message": {"role": "assistant", "content": "…"}, "finish_reason": "stop"}],
  "usage": {
    "prompt_tokens": 10, "completion_tokens": 5, "total_tokens": 15,
    "prompt_tokens_details": {"cached_tokens": 0}, "completion_tokens_details": {"reasoning_tokens": 0},
    "cost": 0.0123, "billing": "api"
  }
}
```

`finish_reason` is `stop` or `length`. `cost` is in US dollars: what the provider reports it billed (OpenRouter, or a
self-chosen server that sends `usage.cost`), else the catalog's price, else `null` for "unknown". `billing` is `api` or `plan`; a plan's `cost` is always `null`.

With `stream`: `data:` lines with `chat.completion.chunk` objects (`choices[0].delta.content`), one with the `finish_reason`, one with
`"choices": []` and the `usage`, then `data: [DONE]`.

### Errors

```json
{"error": {"code": "rate_limit", "type": "rate_limit", "message": "…", "retry_after": 3, "upstream_status": 429}}
```

| `code` | HTTP | Meaning | Caller |
|---|---|---|---|
| `auth` | 401 | Missing or wrong key; not signed in, or the sign-in has ended | stop |
| `plan_limit` | 402 | The plan's quota is used up | stop |
| `billing` | 402 | Out of money or credits, a daily limit with a long or unknown wait, or the plan demands paid extra usage | stop |
| `rate_limit` | 429 | Too many calls at once, or a daily limit that ends within a minute | retry, after `retry_after` seconds if given |
| `network` | 502 | No connection, timeout, or an error on the provider's side | retry |
| `bad_request` | 400 (404 for a wrong path) | This request cannot work: wrong field, unknown model, too long, refused content | fail this request |
| `gateway_token` | 401 | Wrong gateway token | bug in the caller |
| `internal` | 500 | Bug in the gateway | |

`retry_after` (also the `Retry-After` header) and `upstream_status` may be `null`. When a stream fails before its first text, the response is this
JSON with its HTTP status. When it fails later, the object arrives as a last `data:` line and there is **no `[DONE]`**. Keys and tokens are
removed from messages.

## `catalog [--provider ID] [--live] [--base-url URL]`

One line, `{"providers": […], "provider": ID|null, "models": […]|null, "source": "registry"|"live"|null}`. Without `--provider` there are no
models. `--live` asks the provider (10 s limit) and needs its key or account; `--provider other --live` needs `--base-url`. On failure the line
is the error object above.

- Provider: `id`, `label`, `prefix`, `auth` (`api_key`, `account`, `none`), `billing`, `fields` (`{name, label, secret}`, `name` being the
  environment variable), `required_sets` (configured when all variables of any one set have a value), `needs_base_url`, `default_model`, `live`
  (whether `--live` works).
- Model: `id` (with prefix), `name`, `price_in` and `price_out` (dollars per million tokens, or `null`), `max_input_tokens` (or `null`), `chat`
  (`false` for models that cannot translate, `null` when unknown).

## `login ACCOUNT`

Prints events until `done` or `error`. Closing stdin cancels; so does a limit of 10 minutes.

| Event | |
|---|---|
| `{"event":"auth_url","url"}` | Open this page in the browser |
| `{"event":"device_code","user_code","url","expires_in"}` | Open the page and let the user enter the code |
| `{"event":"paste_allowed"}` | The user may paste the address of the last page; send it as one line on stdin. Not needed when the browser comes back by itself |
| `{"event":"progress","message"}` | |
| `{"event":"done","account"}` | Signed in |
| `{"event":"error","code","message"}` | `closed` (Twinlex does not offer it), `unknown_account`, `port_busy`, `timeout`, `cancelled`, `failed` |

`login claude` signs in, and `claude/…` calls, with Claude Code's own client id and headers, as pi-ai does. Anthropic does not allow this for
other apps and may block the account: Twinlex shows no warning in the app (owner decision, 2026-12-24).

`login chatgpt` follows OpenAI's [Sign in with ChatGPT](https://developers.openai.com/siwc/token-sharing-open-source) (`src/chatgpt.ts`, on
`openid-client`). The first sign-in registers Twinlex and needs port 1455; the client id OpenAI issues is used again at later sign-ins, which may
use any port. A sign-in that does not finish drops that id, so the next attempt registers anew. That is also how to change to another ChatGPT
account: signing in with one under the old id is refused once, and works the second time.

The page the browser shows at the end is `src/oauth-page.ts`. The build puts it in the place of pi-ai's page (`scripts/sign-in-page.ts`) and fails
when that no longer works after an update of pi-ai.

## `accounts` and `logout ACCOUNT`

`{"accounts": [{"id", "label", "billing", "signed_in", "expired"}]}`; `expired` means the provider ended the sign-in and the user has to sign in
again. `logout` deletes the tokens from this machine and prints `{"account": ID, "signed_in": false, "revoked": true|false|null}`.
For ChatGPT it also ends the session at OpenAI: `revoked` is `false` when OpenAI did not confirm that within about 30 seconds. It is `null` for
other accounts, or when there was nothing to end.

## Changing providers

`src/providers.ts` is the table of open providers and accounts, and of the closed ones with the reason. When a new pi-ai version adds a provider
or a sign-in, `test/providers.test.ts` fails until it is listed on one side. Another way to reach a model is a new file in `src/routes/` that
exports a `Route`, listed in `src/routes/index.ts`.

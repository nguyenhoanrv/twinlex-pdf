// The local HTTP server: loopback only, a random port, and a token that only the process that started the gateway knows.
// It uses Bun.serve: Bun's node:http does not tell when a client hangs up, and a call nobody waits for would run on and be billed.
import { randomBytes, timingSafeEqual } from "node:crypto";
import { errorResponse, handleChat } from "./chat.ts";
import { GatewayError, toGatewayError } from "./errors.ts";
import type { Route } from "./routes/route.ts";

const MAX_BODY_BYTES = 32 * 1024 * 1024;

function authorized(request: Request, token: string): boolean {
  const given = Buffer.from(request.headers.get("authorization") ?? "");
  const wanted = Buffer.from(`Bearer ${token}`);
  return given.length === wanted.length && timingSafeEqual(given, wanted);
}

/** `routes` may still be loading: requests wait for them. */
export function startServer(routes: Promise<readonly Route[]>): { port: number; token: string } {
  const token = randomBytes(32).toString("hex");
  const server = Bun.serve({
    hostname: "127.0.0.1",
    port: 0,
    idleTimeout: 0, // a model may think for minutes before its first word
    maxRequestBodySize: MAX_BODY_BYTES,
    development: false,
    async fetch(request) {
      if (!authorized(request, token)) return errorResponse(new GatewayError("gateway_token", "thiếu hoặc sai token của cổng"));
      if (request.method !== "POST" || new URL(request.url).pathname !== "/v1/chat/completions") {
        return Response.json(new GatewayError("bad_request", "cổng chỉ có POST /v1/chat/completions").toBody(), { status: 404 });
      }
      const raw = await request.text();
      return handleChat(await routes, raw, request.signal);
    },
    error: (error) => errorResponse(toGatewayError(error)),
  });
  if (server.port === undefined) throw new Error("the server has no port");
  return { port: server.port, token };
}

// A stand-in for the whole internet: a proxy that sends every connection, whatever its host, to one local HTTPS server. The compiled gateway
// runs unchanged against it (HTTPS_PROXY plus a throwaway certificate authority), and any host it tries to reach shows up in `requests`.
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { type AddressInfo, connect, createServer, type Socket } from "node:net";
import os from "node:os";
import path from "node:path";

const HOSTS = [
  ...["api.openai.com", "openrouter.ai", "api.anthropic.com", "generativelanguage.googleapis.com", "aiplatform.googleapis.com"],
  ...["api.mistral.ai", "api.deepseek.com", "bedrock-runtime.us-east-1.amazonaws.com", "twinlex-test.openai.azure.com", "opencode.ai"],
  ...[
    "api.x.ai",
    "auth.x.ai",
    "auth.openai.com",
    "auth.kimi.com",
    "platform.claude.com",
    "api.kimi.com",
    "api.groq.com",
    "integrate.api.nvidia.com",
  ],
];

export interface Seen {
  host: string;
  path: string;
  method: string;
  headers: Record<string, string>;
  body: string;
  /** The parsed body of a JSON request. */
  json: Record<string, unknown>;
  /** Set once the gateway has hung up before the answer was finished. */
  aborted: boolean;
}

export type Reply = (request: Seen, signal: AbortSignal) => Response | Promise<Response>;

export interface Upstream {
  requests: Seen[];
  /** Hosts of every connection, including ones that were never answered. */
  connections: string[];
  /** Decides the answers; each test sets its own. */
  reply: Reply;
  /** Environment that leads a process here. */
  env: Record<string, string>;
  stop(): void;
}

function openssl(args: string[], cwd: string): void {
  const run = Bun.spawnSync(["openssl", ...args], { cwd, stdout: "ignore", stderr: "pipe" });
  if (!run.success) throw new Error(`openssl ${args[0]} failed: ${run.stderr.toString()}`);
}

function makeCertificates(dir: string): void {
  const caConfig =
    "[req]\ndistinguished_name=dn\nx509_extensions=ca\nprompt=no\n[dn]\nCN=Twinlex test CA\n[ca]\nbasicConstraints=critical,CA:TRUE\n";
  writeFileSync(path.join(dir, "ca.cnf"), `${caConfig}keyUsage=critical,keyCertSign\nsubjectKeyIdentifier=hash\n`);
  const names = HOSTS.map((host) => `DNS:${host}`).join(",");
  writeFileSync(path.join(dir, "leaf.cnf"), `subjectAltName=${names}\nextendedKeyUsage=serverAuth\nauthorityKeyIdentifier=keyid\n`);
  const newKey = ["-newkey", "rsa:2048", "-nodes"];
  openssl(["req", "-x509", ...newKey, "-days", "2", "-config", "ca.cnf", "-keyout", "ca.key", "-out", "ca.pem"], dir);
  openssl(["req", "-new", ...newKey, "-subj", "/CN=twinlex-test", "-config", "ca.cnf", "-keyout", "leaf.key", "-out", "leaf.csr"], dir);
  const signing = ["-CA", "ca.pem", "-CAkey", "ca.key", "-set_serial", "2", "-days", "2", "-extfile", "leaf.cnf"];
  openssl(["x509", "-req", "-in", "leaf.csr", ...signing, "-out", "leaf.pem"], dir);
}

function parseJson(text: string): Record<string, unknown> {
  try {
    return JSON.parse(text);
  } catch {
    return {};
  }
}

export function startUpstream(): Upstream {
  const dir = mkdtempSync(path.join(os.tmpdir(), "twinlex-upstream-"));
  makeCertificates(dir);
  const requests: Seen[] = [];
  const connections: string[] = [];
  const web = Bun.serve({
    hostname: "127.0.0.1",
    port: 0,
    idleTimeout: 0,
    tls: { cert: Bun.file(path.join(dir, "leaf.pem")), key: Bun.file(path.join(dir, "leaf.key")) },
    async fetch(req) {
      const body = await req.text();
      const url = new URL(req.url);
      const seen: Seen = {
        host: (req.headers.get("host") ?? "").replace(/:\d+$/, ""),
        path: url.pathname + url.search,
        method: req.method,
        headers: Object.fromEntries(req.headers),
        body,
        json: parseJson(body),
        aborted: false,
      };
      req.signal.addEventListener("abort", () => {
        seen.aborted = true;
      });
      requests.push(seen);
      return upstream.reply(seen, req.signal);
    },
  });
  const sockets = new Set<Socket>();
  const proxy = createServer((client) => {
    sockets.add(client);
    client.on("close", () => sockets.delete(client));
    client.on("error", () => client.destroy());
    client.once("data", (head) => {
      connections.push(/^CONNECT ([^: ]+)/.exec(head.toString("latin1"))?.[1] ?? head.toString("latin1").split("\r\n")[0]!);
      const server = connect(web.port!, "127.0.0.1", () => {
        client.write("HTTP/1.1 200 OK\r\n\r\n");
        client.pipe(server);
        server.pipe(client);
      });
      server.on("error", () => client.destroy());
      server.on("close", () => client.destroy());
      client.on("close", () => server.destroy());
    });
  });
  proxy.listen(0, "127.0.0.1");
  const upstream: Upstream = {
    requests,
    connections,
    reply: () => new Response("unexpected request", { status: 500 }),
    env: {
      HTTPS_PROXY: `http://127.0.0.1:${(proxy.address() as AddressInfo).port}`,
      NODE_EXTRA_CA_CERTS: path.join(dir, "ca.pem"),
    },
    stop() {
      for (const socket of sockets) socket.destroy();
      proxy.close();
      web.stop(true);
      rmSync(dir, { recursive: true, force: true });
    },
  };
  return upstream;
}

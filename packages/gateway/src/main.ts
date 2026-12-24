// twinlex-gateway <command>; every command answers with JSON lines on stdout. README.md describes them for the core and the app.
import "./startup.ts"; // first: cleans the environment before pi-ai loads
import { parseArgs } from "node:util";
import { registerLazyBedrockProvider } from "@earendil-works/pi-ai/lazy-bedrock-provider";
import { registerLazyOAuthFlows } from "@earendil-works/pi-ai/lazy-oauth";
import { AccountsStore, accountsPath } from "./accounts-store.ts";
import { secretsOf } from "./environment.ts";
import { GatewayError, toGatewayError } from "./errors.ts";
import { ACCOUNTS, accountById } from "./providers.ts";
import { redact } from "./redact.ts";
import type { Route } from "./routes/route.ts";
import { startServer } from "./server.ts";

// pi-ai finds these through paths a compiled executable does not have. The `lazy` forms import them by name, so Bun puts them inside the
// executable, and load them at first use: the AWS SDK alone would slow every start.
registerLazyOAuthFlows();
registerLazyBedrockProvider();

const USAGE = `dùng: twinlex-gateway serve
      twinlex-gateway catalog [--provider ID] [--live] [--base-url URL]
      twinlex-gateway login TÀI-KHOẢN
      twinlex-gateway logout TÀI-KHOẢN
      twinlex-gateway accounts`;

/** Resolves once the line is out: exiting earlier cuts long lines off at the size of the pipe's buffer. */
const print = (value: unknown) => new Promise<void>((resolve) => process.stdout.write(`${JSON.stringify(value)}\n`, () => resolve()));
const store = new AccountsStore(accountsPath(process.env));

async function serve(): Promise<void> {
  // The caller holds stdin open; when it exits, however it exits, stdin closes and the gateway goes too.
  process.stdin.on("end", () => process.exit(0));
  process.stdin.on("close", () => process.exit(0));
  process.stdin.resume();
  // One failed call inside an SDK must not end the calls of everyone else.
  const report = (error: unknown) => {
    const text = error instanceof Error ? `${error.name}: ${error.message}` : String(error);
    process.stderr.write(`twinlex-gateway: ${redact(text, secretsOf(process.env)).slice(0, 500)}\n`);
  };
  process.on("uncaughtException", report);
  process.on("unhandledRejection", report);
  const routes = Promise.withResolvers<readonly Route[]>();
  const { port, token } = startServer(routes.promise);
  await print({ port, token });
  // Reading the catalogs of all providers takes longer than everything above, so the caller already has the port meanwhile.
  import("./routes/index.ts").then(({ createRoutes }) => routes.resolve(createRoutes(process.env, store))).catch(routes.reject);
}

async function accounts(): Promise<void> {
  const signedIn = new Set((await store.list()).map((c) => c.providerId));
  const list = ACCOUNTS.map(async ({ id, label, provider, billing }) => ({
    ...{ id, label, billing, signed_in: signedIn.has(provider), expired: await store.isExpired(provider) },
  }));
  await print({ accounts: await Promise.all(list) });
}

async function logout(id: string): Promise<void> {
  const account = accountById(id);
  if (!account) throw new GatewayError("bad_request", `không biết tài khoản ${JSON.stringify(id)}`);
  const { signOut } = await import("./routes/account.ts");
  const revoked = await signOut(account, store);
  await print({ account: id, signed_in: false, revoked });
}

async function run(): Promise<number | undefined> {
  const [command, ...rest] = process.argv.slice(2);
  const [id] = rest;
  if (command === "serve" && !id) return void (await serve());
  if (command === "accounts" && !id) return await accounts().then(() => 0);
  if (command === "logout" && id && rest.length === 1) return await logout(id).then(() => 0);
  if (command === "login" && id && rest.length === 1) {
    const { runLogin } = await import("./login.ts");
    return await runLogin(id, store, process.stdin, print);
  }
  if (command === "catalog") {
    const options = { provider: { type: "string" }, live: { type: "boolean" }, "base-url": { type: "string" } } as const;
    const { values } = parseArgs({ args: rest, options });
    const { buildCatalog } = await import("./catalog.ts");
    await print(await buildCatalog({ provider: values.provider, live: values.live, baseUrl: values["base-url"] }, process.env, store));
    return 0;
  }
  process.stderr.write(`${USAGE}\n`);
  return 2;
}

try {
  const code = await run();
  if (code !== undefined) process.exit(code);
} catch (error) {
  if ((error as NodeJS.ErrnoException).code?.startsWith("ERR_PARSE_ARGS")) {
    process.stderr.write(`${USAGE}\n`);
    process.exit(2);
  }
  await print(toGatewayError(error).toBody());
  process.exit(1);
}

# Contributing

Thanks for helping improve Twinlex PDF. Contributions should be small, specific and covered by the existing test system where practical.

## Before changing code

1. Read [docs/development.md](docs/development.md) and the README for the affected package.
2. Search existing issues and pull requests to avoid duplicate work.
3. For larger behavior or architecture changes, open an issue first and agree on the approach.
4. Keep changes focused; do not mix unrelated formatting or cleanup with a functional fix.

## Development setup

The repository requires npm, uv, Python 3.12 or 3.13, Node.js 22.13 or later, Bun and a recent Rust toolchain:

```bash
npm install
uv sync
npm run build --workspace @twinlex/gateway
```

Useful repository-wide checks:

```bash
npx turbo run lint typecheck test
npx turbo run lint typecheck --filter=@twinlex/core
npx turbo run typecheck test --filter=@twinlex/desktop
npm run gen --workspace @twinlex/contracts -- --check
```

See [docs/development.md](docs/development.md) for package-specific commands, test shards, golden tests and installer builds.

## Pull requests

- Branch from `main`.
- Use a descriptive title and explain the problem, implementation and test coverage.
- Add or update focused tests for changed behavior.
- Run the smallest relevant validation before opening the PR; run the full relevant package checks when feasible.
- Commit generated contract code when schemas change.
- Do not commit API keys, personal PDFs, sample data or private machine paths.
- Use `CHANGELOG.md` for user-visible changes in the next release.

## Schema changes

Schemas under `packages/contracts/schema/` are shared by Python, Rust and TypeScript.

```bash
npm run gen --workspace @twinlex/contracts
npm run gen --workspace @twinlex/contracts -- --check
npm test --workspace @twinlex/contracts
```

Review both the JSON schemas and their generated Python, Rust and TypeScript types.

## Documentation

Keep root and package READMEs concise. Put detailed CLI, architecture and test information in `docs/` and link to it from the README. Verify relative links and keep commands consistent with `docs/development.md`.

## Reporting bugs

Open a bug issue and include:

- exact steps to reproduce;
- expected and actual behavior;
- OS, app/core version and relevant model/provider;
- minimal sample files or a clear description of why a sample cannot be shared;
- relevant redacted logs.

Never include API keys or private document contents in issues or attachments.

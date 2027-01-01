# Security Policy

## Reporting a vulnerability

Please report suspected vulnerabilities privately through GitHub's **Private vulnerability reporting** feature for this repository. It allows the maintainer to investigate and coordinate a fix before public disclosure.

Do not open a public issue for a vulnerability. Please include:

- affected component and version or commit;
- reproduction steps or a proof of concept;
- impact and likely attack scenario;
- suggested mitigation, if known.

If private vulnerability reporting is unavailable, contact the repository owner through GitHub and ask for a private channel. Do not post credentials or secrets in the request.

## Important handling rules

- Twinlex PDF keeps API keys and the tokens of signed-in accounts out of the interface and on the user's machine, in files only the user can read. How: [docs/reader-app.md](docs/reader-app.md#where-the-key-is-kept).
- The local model gateway (`twinlex-gateway`) listens on the loopback address only and refuses requests without its one-time token. A way around either is a vulnerability.
- Never send real API keys, the file `accounts.json`, private documents or personal data when reporting or reproducing a vulnerability.
- Redact `*_API_KEY`, `*_API_BASE`, local paths and private document text from logs and attachments.

## Disclosure

We aim to acknowledge valid reports promptly, prepare and test a fix, and publish a responsible disclosure after a release or mitigation is available. Timelines may vary for complex or third-party issues.

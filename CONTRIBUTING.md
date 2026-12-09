# Contributing to Code Goblins V2

Welcome. Goblins is an MIT-licensed local-first coding-agent workshop. Keep the controller small, the UI accessible, and agent authority explicit.

## Get a development checkout

Use Linux (including an appropriate WSL2 guest), Git, Rust 1.95+, Node.js 24, npm, Python 3 and OpenSSL 3. For real terminal execution, install the pinned Herdr Core 0.1.23 from its official distribution. Provider accounts, Redis and an embedding service are optional for fixture tests.

```sh
git clone https://github.com/fpresta0607/code-goblins-rust-v2.git
cd code-goblins-rust-v2
npm --prefix apps/web ci --include=dev
sh scripts/check.sh
(cd apps/web && npx --no-install playwright install --with-deps chromium)
npm --prefix apps/web run test:browser
```

See [operations](docs/operations.md) for starting the controller, [design](DESIGN.md) for the visual system and [AGENTS.md](AGENTS.md) for repository conventions.

## Submit a change

Use a focused branch and PR. Explain the problem, exact change, affected acceptance gates, test commands and observed outcomes. Include real application captures for UI changes. Preserve lockfiles, project boundaries and original attribution. Do not commit private project data, account tokens, local state, or generated dependency directories.

Use the existing Rust controller, ACP SDK, MCP broker, Herdr, event journal and React components. Do not add a second scheduler or provider-specific driver merely to work around an unsupported ACP capability. Keep unsupported features visibly disabled. Follow the [production acceptance contract](docs/production-acceptance.md).

An independent reviewer must inspect consequential changes; the author cannot certify their own work. Passing fixtures is not proof of live provider, hardware, or production readiness. Do not incur external model costs without owner approval. Do not change release status, weaken checks, or publish an unqualified release.

For security issues, follow [SECURITY.md](SECURITY.md) rather than posting secrets or exploit details in a public issue.

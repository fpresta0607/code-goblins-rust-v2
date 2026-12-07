# Security policy

Code Goblins V2 is currently a development preview. No production-supported version or response-time guarantee is implied.

## Report a vulnerability

Use the repository's [Security tab](https://github.com/fpresta0607/code-goblins-rust-v2/security) and private vulnerability reporting if the maintainer has enabled it. If private reporting is not available, request a private contact channel through a minimal public issue without disclosing exploit details. Never post credentials, controller tokens, private paths, source code, or customer data publicly.

Include the exact commit, platform, adapter version, affected boundary, redacted reproduction, expected and observed behavior. Test only on systems and accounts you own or are authorized to test. Avoid live provider requests and destructive testing.

## Trust boundaries

- The owner controller and Redis bind to local private interfaces. Do not publish those ports to the internet. Use the separate, scoped paired-phone gateway with operator-managed HTTPS.
- Install trusted adapter and MCP executables explicitly; registry discovery does not establish code trust. A model or tool response cannot grant authority.
- SQLite and Git own durable decisions and source identity. Redis is derived state, not permission or lease authority.
- Use dedicated private state directories, scoped credentials and explicit worktree containment. Resource admission is not hard process enforcement, and filesystem isolation alone is not a network sandbox.
- A recorded tool request or single-use permission choice does not prove an operation ran. Reconcile uncertain effects before retrying.
- Never run an untrusted development archive. Verify its exact commit and provenance; CI disposable signing keys do not represent a production release identity.

See [capability boundaries](docs/capabilities.md), [operations](docs/operations.md), and [production acceptance](docs/production-acceptance.md).

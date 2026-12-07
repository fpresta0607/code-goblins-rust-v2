# Temporal orchestration and shared state

The owner chose SQLite WAL plus Redis 8. Do not add Neo4j or a separate
Graphiti runtime. Borrow temporal knowledge concepts, not another engine.

## Data and recovery contract

- The Rust controller is the single durable authority. Git owns source
  identities; Herdr owns the terminal processes.
- SQLite triggers write an observation in the same transaction as a change
  to a task, session, turn or takeover. A rollback therefore leaves neither
  a false current state nor a false event. The immutable sequence orders
  committed observations independently of wall-clock time.
- The original domain update time and the observation time are separate.
  The initial baseline describes what is visible at migration, not an
  invented history. A later observation of the same entity supersedes it
  without deleting the earlier evidence.
- The current index is a projection, not an execution queue. An observation
  includes only bounded identifiers, state, relationship and reservation
  metadata, not prompts, secrets, environment or terminal contents.
- Optional Redis values expire after 15 seconds. Scope, authoritative
  revision and a SQLite-held SHA-256 digest must match. A changed revision,
  corrupt value, failed client, or saturated cache admission falls back to
  SQLite. Neither cache data nor event arrival grants execution authority.
- Cache and replay namespaces belong to an installation, not a global
  project name. Use a new installation identity when cloning a database to
  another independent controller. Do not share a SQLite WAL directory over
  a network filesystem.
- A disconnected worker is uncertain. Existing local recovery and the
  separate prospective WorkerLedger preserve reservations and fence stale
  writes; transport, host identity and unified local/remote write arbitration
  are separate release gates.

## Read interfaces

Local authenticated owner API:

- GET /v2/orchestration/current?project_id=atlas (omit project_id for all)
- GET /v2/orchestration/history?project_id=atlas&after=0
- GET /v2/orchestration/stream?project_id=atlas&after=0
- GET /v2/orchestration/diagnostics

The stream uses SSE with a committed event cursor as its ID. Reconnect with
Last-Event-ID or the last processed cursor, and deduplicate by sequence.
The initial snapshot is limited to 256 entities and labels truncation;
replay pages are limited to 256 observations and report whether more remain.
The current SSE implementation checks the durable store every 500 ms; it is
not a Redis Streams transport or a measured latency guarantee. A client that
needs a complete view should replay all history pages, then reconcile a fresh
snapshot periodically. A project archive changes visibility and invalidates
cached snapshots; it is not itself a projected task state transition.

The MCP bridge provides goblins_orchestration_current and
goblins_orchestration_history. The caller cannot choose another project.
Only the owner-bound writable CEO may set portfolio=true. Read-only
reviewers remain project scoped. These observations do not grant authority.

## Optional local Redis adapter

Without any configuration, the daemon uses SQLite only. The owner can
configure an independently operated Redis service on numeric loopback:

```sh
export GOBLINS_REDIS_PORT=6379
export GOBLINS_REDIS_CLI=/usr/bin/redis-cli
# For a separately configured ACL account:
export GOBLINS_REDIS_USER=goblins
export GOBLINS_REDIS_PASSWORD_FILE=/absolute/private/redis-password
```

The password file must be an owner-only regular file, outside project
checkouts. Do not expose Redis directly to agents or the public network.
Configure a restricted ACL for the installation's keys and the GET/SETEX
operations; the daemon never needs database-wide administrative commands.
Same-OS-user processes are not isolated by file permissions alone. Keep
untrusted jobs in the supported isolation profiles.

The first adapter reuses redis-cli, with bounded concurrency, response sizes
and command execution timeouts, avoiding a new wire-protocol implementation.
It is not the eventual native asynchronous Redis connection pool. Benchmark
the native implementation before claiming a throughput improvement.

Redis Streams, vector search, model-scoped embeddings, remote TLS Redis,
multi-host worker execution, signed platform packaging and live fault
injection remain separately tracked production gates. RDS/PostgreSQL is
not required for local use; database HA would require a separate migration
and failover contract, not copying a live WAL between nodes.

## Documentation references

Context7 references consulted for this design:
[Redis cache expiration](https://redis.io/docs/latest/develop/using-commands/keyspace/),
[Redis Streams](https://redis.io/docs/latest/develop/data-types/streams/),
[Redis ACLs](https://redis.io/docs/latest/operate/oss_and_stack/management/security/acl/),
and [Graphiti temporal edges](https://github.com/getzep/graphiti/blob/main/graphiti_core/edges.py).

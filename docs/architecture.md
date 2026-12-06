# Architecture

## One owner per responsibility

The Rust `SessionService` owns durable job requests, admission, operation deduplication, and the projection shown in Home.
Herdr owns persistent terminals and their supported lifecycle.
The selected coding harness owns its coding conversation.
The operating system supplies measurements and supported resource enforcement.

`goblinsd` is an HTTP and CLI adapter over the same service.
The React app uses that HTTP API directly.
There is no proxy through the legacy Go application and no second terminal daemon.

## Launch protocol

1. Normalize the project directory and executable, validate resources, and persist an immutable request under a user-visible session ID.
2. Reconcile existing reservations before considering queued work.
3. Compare each job's request with global reservations, actual headroom, disk capacity, and concurrency policy.
4. Connect to the configured Herdr session and validate its protocol and core identity.
5. Persist a unique launch UUID, exact argv, labels, core identity, and held reservation before calling `terminal.run`.
6. Bind the returned terminal address to that immutable core identity.
7. If the reply is lost, search for that launch label and compare the exact saved command and directory.
8. Preserve uncertainty when there is no unique match; never create a replacement terminal automatically.

Display names are bounded labels, not identities.
Goblins does not infer completion from screen text or an agent's self-reported status.

## Durable input

Every input or control action carries an operation ID scoped to its session.
The action's kind and payload digest are recorded before the RPC.
A completed duplicate returns the saved result.
A reused ID with different content is a conflict.
An unresolved operation remains explicit and cannot silently replay its input.
After inspection, an operator can record a separate immutable acknowledgement.
That acknowledgement hides the unresolved warning without changing the original operation result or making its ID replayable.
It cannot release a resource reservation or bypass an outstanding queued cancellation.

## Resource accounting

Reservations answer whether the configured job budget has room.
Actual headroom answers whether other applications have consumed that room.
The two checks are separate so memory already used by running jobs is not subtracted twice.
Instantaneous CPU utilization is displayed as information; concurrency and CPU reservations drive admission.
The first CPU sample is unknown until a later sample supplies a meaningful interval.

Default disk accounting conservatively counts all active disk reservations.
The resource primitive also supports mount-scoped disk accounting without dropping other jobs from global CPU or memory accounting.
The scheduler intentionally favors a conservative answer over treating unmeasured capacity as free.

Required Linux enforcement places the executable inside a unique systemd user scope.
The scope derives from the launch UUID, not the reusable display name.
Scope cleanup precedes reservation release.
A failed cleanup keeps an exited invocation distinct from an outstanding resource reservation.

## Workspaces and verification

The workspace module inspects Git roots, common directories, branches, and detached HEADs.
It fingerprints actual content, executable permissions, and symlink targets without staging changes.
Ignored files, external inputs, policy, and toolchain identity need explicit treatment when issuing a gate receipt.
Matching scans are a consistency check, not an adversarial filesystem snapshot.

The runtime does not label a zero exit status as verified delivery.
Workflow nodes can call established repository check tools and pause for a human approval.
Delivery authority and verification receipts must remain explicit as those policies are extended.

## Platform boundaries

The controller targets Linux and macOS; Windows uses WSL2.
Hard resource enforcement currently targets a suitable Linux systemd user manager.
macOS provides monitoring and admission without claiming Linux cgroup behavior.
A standalone Mac does not need a Windows computer.
VM/WSL measurements represent the guest environment, so the outer host still needs an appropriately sized VM budget.

## Web boundary

The API listens on loopback and validates the exact local Host and Origin.
Protected API reads and writes require the per-instance token.
Home receives its bootstrap from the same trusted origin, without a token in the URL.
The daemon does not expose an unauthenticated LAN listener.

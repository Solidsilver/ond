# Overview backend handoff

Stage 1 adds no view, route, icon or widget. The UI can use these APIs without
knowing Audiobookshelf payloads. Book changes still go through normal sync;
`Capabilities::live_updates` remains false.

## View integration

`ViewCtx::server: &app::server::State` exposes:

- `admin: Option<Arc<dyn sources::admin::Admin>>`: presence gates the Server
  place. `admin.can()` gates controls. No role check belongs in the UI.
- `name`: custom account name, falling back to its server address.
- `open`, `work_offline` and `data`.

`data` holds `overview`, `tasks`, `listeners`, `online_users`, `libraries`,
`live`, `last_error` and `last_refresh`. Counts and absent server fields remain
optional. `last_refresh` is a `SystemTime`, retained offline. `last_error` is
`ServerFailure { failure, forbidden, signed_out }`; its `failure.message()` is
ready to show. An unchanged refresh records its time without requesting a frame.

Push `Action::Server(ServerAction::Open)` on entering the place, and
`Action::Server(ServerAction::Close)` on every exit, including back/forward
navigation. Open is idempotent. The backend adds no route, so the UI must wire
these entry/exit actions into its navigation. Work Offline calls
`ServerAction::WorkOffline(true)`; returning online calls it with `false`.
This hook governs server management; it does not implement a general app-wide
Work Offline mode or its UI.

Other actions are `Refresh`, `Scan { library, full }` and
`CancelScan(library)`. Scan/cancel require an open, connected page; cancel also
requires `data.live`. Writes are never queued for reconnection. Show the local
error if the action loses its connection. The matching Bridge methods are
`server_access(source)`, `open_server(admin, data)`, `close_server()`,
`refresh_server()`, `scan_server(library, full)` and
`cancel_server_scan(library)`; views should use Actions instead.

Each opening has a page generation in addition to Bridge's sign-in scope.
Closing aborts the stream, HTTP jobs and backoff. Sign-out/account switch end
the worker too. A network failure in ordinary sync suspends it; a successful
sync resumes it if Server remains open. A 403 rechecks the source's rights and
removes `admin` when revoked. Signed-out live credentials use the app's normal
sign-in flow.

Finished tasks stay for the account session, including across page reopenings.
`Task::progress` is a 0–1 fraction; scans have none. If a running task disappears
from a fallback poll, it becomes `is_finished` with no `finished` timestamp:
its outcome was not observed. A scan finish (including that disappearance)
triggers an account sync. Library events refresh the summaries; backup-applied
also triggers sync. User-offline events re-read authoritative online users
because ABS emits one event per socket, even if another remains connected.

## Source API

`sources::admin` defines `Admin`, `AdminCaps`, `Overview`, `ServerInfo`,
`Counts`, `Task`, `TaskKind`, `Listener`, `Listeners`, `OnlineUser`,
`LibrarySummary`, `Event`, `Events` and `EventStream`. Timestamps are `Stamp`,
positions and durations are `Position`, and ids are source-local strings.
`Admin` has only stage-one operations: `overview`, `tasks`, `listeners`,
`libraries_summary`, `scan`, `cancel_scan`, `events`, all with `NotSupported`
defaults. `Source::admin()` defaults to `None`; `refresh_admin()` rechecks
rights on a saved login or refusal. ABS grants a handle only for root/admin.
An event stream owns its connection; dropping it stops all socket work.

## Audiobookshelf details and limits

`abs::admin` provides `authorize`, `server_stats`, `tasks`, `open_sessions`,
`online_users`, `admin_libraries`, `library_issue_count`, `scan_library`, and
cached `role`. Login, OpenID, refresh, me and authorize update the cached role.
Library totals come from `GET /api/libraries?include=stats`; issue totals come
from `GET /api/libraries/:id/items?limit=1&filter=issues`. The latter reads at
most one minified item, avoiding the full issue list or filter-data dictionaries.

`abs::realtime::Connection` owns a bounded typed event receiver and worker.
`commands()` returns a non-owning `Commands` sender for `CancelScan`,
`SetLogListener` and `RemoveLogListener`; commands while down fail immediately.
It speaks direct Engine.IO v4 WebSocket and the socket.io default namespace at
any configured base path. `rust_socketio` 0.6.0 was rejected because its
`rust_engineio` dependency brings reqwest 0.12 alongside the workspace's 0.13.
The existing Tokio runtime is used, with capped 250 ms–30 s reconnect backoff.
Tokens travel only in auth frames. Transport logging is suppressed on its
worker because tungstenite trace logging includes frame contents. Expiry uses
the exact ABS message `Token expired` and the HTTP client's single-flight
refresh, then reauthenticates the same socket.

The source-level event API intentionally omits log controls and log events;
the ABS transport supports them for stage 4. User editing, backup listing,
settings edits and other later-stage operations are absent. Overview exposes
watcher and automatic-backup enablement from authorize; newest-backup age is
unknown because stage 1 does not fetch the backup listing. Real server checks
are in TESTING.md. No live server or hardware check is implied by fake-server
tests.

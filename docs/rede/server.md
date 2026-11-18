# Rede: managing the server

Status: stage 1 backend implemented; Overview UI and later stages planned. Written 18 November 2026 for the next Rede beta. Claims about Audiobookshelf were checked against its source at 2.37.2; file references are to `server/` in that tree. Rede's overall plan is in [the design](design.md); the API Rede already uses is in [abs-api.md](abs-api.md).

An Audiobookshelf admin today runs the server from its web page. This plan puts the day-to-day running of the server in Rede: what the server is doing now, its libraries, its users, its backups, its logs and its settings. It covers the server, not the books: editing metadata, matching, covers, chapters and uploads stay in the web page for now (see [Later](#later)).

## Goals

- The first thing an admin wants to know is answered at a glance: is the server healthy, is anything running, who's listening, is anything wrong.
- Every admin job in scope can be done without opening the web page, and done faster: keyboard throughout, nothing hidden behind a modal that a row or a sheet would do.
- Nothing destructive happens by surprise. Every such action says what goes, what stays (files on disk are never touched by anything here), and how many; settings changes can be undone from their toast.
- Live: scans, tasks, listeners and logs update as they happen, and the page costs nothing when nobody's looking at it.
- Shaped so a Jellyfin (and later Plex) server can be managed from the same screens: the screens are built on server-independent models, and what differs is described by the source, not hard-coded in the views.

## Not now

- Editing a book: metadata, covers, matching (including a library's Match all), chapters, merging and splitting, encoding to M4B, embedding metadata into files.
- Uploading books, and uploading a backup file to restore.
- Notifications, email and e-reader devices, RSS feeds, shares, API keys, custom metadata providers, sign-in settings (OpenID). The last is left out on purpose: a mistake there locks every user out, Rede included.
- Settings that only change how the web page looks (bookshelf views, date format, language).
- Podcast libraries' own jobs (episode downloads, feeds). A podcast library can be listed, scanned and configured like any other.

## Decisions

| | |
|---|---|
| Who sees it | Gated per capability, not per role. Audiobookshelf allows these jobs to root and admin users only (`isAdminOrUp` in each controller), so in practice it's admins; the app asks the source what this account may do rather than checking for "admin" itself. |
| Where it lives | A **Server** entry in the sidebar, under the account's other places, present only when the account in view is on a kind of server Rede can manage and may manage something there. It's labelled with the server's name and drawn with that server's logo (see [Server logos](#server-logos)), so it reads as "this server" rather than a generic admin page, and a Jellyfin server later gets its own logo in the same place. Also **Manage server…** in the source switcher's menu and the account's row in Settings › Sources. Rede's Settings stays about Rede. |
| Online only | Nothing here is queued for later. Changing a server from stale data overwrites someone else's change, so every write needs a connection and reports saved or failed at once. Offline, the place shows what it last saw, dimmed, with "Needs a connection". |
| Live updates | For the Server page only: Audiobookshelf's socket.io connection, authenticated with the access token, with polling as the fallback while it's down. Rede doesn't speak the socket today (`AbsSource` reports `live_updates: false`; "connected" in the sidebar means the server answers over HTTP). Books still change through sync, as now: when something here changes books (a scan finishes, a library is deleted, a backup is restored), Rede syncs that account. |
| Models | Server-independent types in `sources::admin`; the Audiobookshelf mapping lives in `AbsSource`. Users, libraries, tasks, backups and logs are typed, because every server has them. Server settings and per-library options are *described* by the source (key, label, help, kind, value, section) and drawn by the app, because no two servers share them. |
| Destructive actions | A confirming sheet that names the thing, the count, and what stays. Restoring a backup and deleting a library also ask for the name to be typed: both are irreversible and both hit every user. |
| Server logos | The [selfh.st icons](https://selfh.st/icons/) (CC BY 4.0): Audiobookshelf, Navidrome, Jellyfin, Plex and Emby are all there, in colour and in light and dark one-colour versions. Bundled, never fetched: no request to a CDN at runtime, works offline, and nothing tells a third party which servers someone runs. |
| Undo | Settings and library options: the toast offers Undo, which writes the previous values back. Creating a user offers Undo (deletes them). Deletions have no undo; that's what the confirmation is for. |

## The screens

The Server place is one page with a section picker at the top (`browse::heading_bar` style): Overview, Libraries, Users, Backups, Logs, Settings. ⌘1–⌘6 move between them while the page has focus. Each section is a list with a detail sheet, as the rest of Rede is.

### Overview

The page that opens first, and the one that says whether anything needs doing.

- **The server**: name (its address), version, and a warning when it's older than 2.36 (CVE-2026-73085, see [abs-api.md](abs-api.md)). Library sizes and counts from `GET /api/stats/server`.
- **Running now**: tasks from `GET /api/tasks` and the `task_started`/`task_finished` events. A library scan shows its library and elapsed time and has **Cancel** (the socket's `cancel_scan`; there's no HTTP route for it). Audiobookshelf reports no progress for a scan, only start and finish, so a scan shows a spinner and time, not a bar; M4B encodes and metadata embeds report `task_progress` and get a bar. Finished tasks stay listed for the session, failed ones in the warning colour with the server's error.
- **Listening now**: open sessions (`GET /api/sessions/open`) with the user, the book's cover and title, the device, and where they are, updated by `user_stream_update` and the `user_online`/`user_offline` events. Users online but not listening are a line under it.
- **Needs attention**: things the server knows are wrong, each with the action that fixes it: a library with items that have issues (missing files; **Remove items with issues…**), automatic backups off or the newest backup older than its schedule (**Back up now**), the folder watcher off, a failed task. When nothing's wrong it says so in one line.
- **Libraries**: one row each with its item count and **Scan**; the full list is the Libraries section.

### Libraries

A list in the server's display order, reordered by dragging (`POST /api/libraries/order`), each with its icon, name, kind, item count, folder count and a **Scan** button. Its menu: Scan, Rescan everything (`?force=1`, which re-reads every file and is slow, so it says so), Remove items with issues…, Edit…, Delete….

The library sheet (new or edit):

- **Name** and **icon** (Audiobookshelf's icon set, as a picker).
- **Kind**: books or podcasts, chosen when it's made and fixed after.
- **Folders**: paths *on the server*, added with a folder browser over `GET /api/filesystem` (which lists the server's directories, not this computer's: the sheet says so, and shows the server's name over the browser). A typed path is checked as you type by listing it through the same route. (`POST /api/filesystem/pathexists` looks like the right call but isn't: it checks a path inside an existing library folder, for uploads.) Removing a folder says that its books leave the library; the files stay.
- **Options**, described by the source. For Audiobookshelf books: watch folders for changes, scan on a schedule (a schedule field: Off, Hourly, Daily at…, Weekly on… at…, or a cron expression, with the next run shown), where metadata comes from first (a list to drag into order: `metadataPrecedence`), the metadata provider, skip matching books that have an ASIN / ISBN, audiobooks only, hide series with one book, continue series with later books only, and mark finished at a percentage or a time left.

Deleting a library removes it and its books from the server's database, with everyone's progress in them; the files on disk stay. The sheet names the library, its book count and the number of users with progress in it, and asks for the name.

### Users

A list of users with type, an online dot, what they're listening to now, and when they were last seen; root first, then admins, then users and guests. Disabled users are dimmed.

The user sheet:

- **Username**, **email**, **password** (on an existing user: **Set new password…**, which never shows the old one), **type** (admin, user, guest; root can't be changed or made), **active**.
- **Permissions** as plain switches: download, edit books (`update`), delete books, upload, see explicit books, create e-reader devices.
- **Libraries**: all, or the ones chosen.
- **Tags**: all, or only books with the chosen tags, or all but books with the chosen tags (`itemTagsSelected` with `selectedTagsNotAccessible`). The tags come from the libraries' filter data.
- **Signed in with OpenID**: shown when linked, with **Unlink…**.
- **Listening**: their stats and recent sessions (`/api/users/:id/listening-stats`, `/listening-sessions`), drawn with the charts the Stats page already uses.

The server refuses to delete root or yourself (`UserController.delete`); Rede doesn't offer it rather than letting the server refuse. Deleting a user says their progress and bookmarks go with them.

### Backups

The backups on the server, newest first, with date, size and server version. **Back up now**; each row: Download… (saved through the system's save panel, streamed to disk), Restore…, Delete….

Restoring replaces the whole server database with the backup's, for every user, and reloads the server. The sheet says that, names the backup's date and server version, warns when that version differs from the server's, and asks for the date to be typed. After a restore Rede re-syncs every account on that server, since anything could have changed.

Below the list, the schedule (Off, Daily at…, Weekly on… at…, or cron), how many to keep, the size limit, and the backup folder on the server (the same folder browser).

### Logs

The server's log, live: the most recent lines from `GET /api/logger-data`, then new ones from the socket after `set_log_listener` with the chosen level. A monospace list (virtualised, it can hold thousands of lines) with time, level in its colour, and message; a level picker; a search field that filters as you type; **Pause** (stops following, keeps collecting); Copy selection, and Save… for what's shown. Leaving the section sends `remove_log_listener`, so the server stops sending.

### Settings

The server's settings that change how it runs, described by the source and grouped:

- **Scanner**: parse subtitles from titles, find covers when there are none, and where from, prefer matched metadata, disable the watcher.
- **Metadata**: store covers with the books, store metadata files with the books (and in what format).
- **Sorting**: ignore prefixes when sorting, and which.
- **Logs**: log level.
- **Advanced**: allow embedding in an iframe, allowed origins.

Audiobookshelf has no route that returns its settings alone: they come with the login response and `/api/authorize` (`serverSettings`), and only the keys in `PATCHABLE_SETTINGS_KEYS` can be changed (`objects/settings/ServerSettings.js`). Each change saves at once, as Rede's own settings do, with Undo in the toast.

## How it's built

### The Audiobookshelf client (`crates/abs`)

- **`abs::admin`**: methods and lenient models for the routes above: `stats/server`, `tasks`, `sessions/open`, `users/online`; libraries (create, update, delete, order, scan, remove issues); users (list, get, create, update, delete, openid-unlink, listening stats and sessions); backups (list, create, delete, download as a stream, apply, path); `filesystem`; `logger-data`; `authorize` for the settings, and `PATCH /settings` and `/sorting-prefixes`. Every response type is lenient the way `model.rs` is: an unknown field is ignored, a missing optional one is `None`. Stage 1 gets all library totals from `GET /api/libraries?include=stats`; issue totals use `GET /api/libraries/:id/items?filter=issues&limit=1`. The filtered total needs at most one minified item, avoiding a full issue list or the filter-data dictionaries.
- **`abs::realtime`**: a socket.io client. Connect, send `auth` with the access token, wait for `init` (which lists online users for an admin) or `auth_failed`; on `Token expired`, refresh through the client's single-flight refresh and authenticate again; reconnect with backoff. Events come out as a typed enum (`TaskStarted`, `TaskFinished`, `TaskProgress`, `UserOnline`, `UserOffline`, `UserStreamUpdate`, `UserAdded`, `UserUpdated`, `UserRemoved`, `LibraryAdded`, `LibraryUpdated`, `LibraryRemoved`, `Log`, `BackupApplied`, and the item events for later) and commands go in (`cancel_scan`, `set_log_listener`, `remove_log_listener`). `rust_socketio` 0.6.0 was evaluated and rejected: its `rust_engineio` dependency brings reqwest 0.12 alongside the workspace's 0.13. Stage 1 uses Engine.IO v4 and socket.io framing over `tokio-tungstenite` on the existing Tokio runtime, with capped reconnect backoff. The token goes in a message, never the URL, and never in a log.

### The source (`crates/sources`)

```rust
// sources::admin
#[async_trait]
pub trait Admin: Send + Sync {
    fn can(&self) -> AdminCaps; // tasks, libraries, users, backups, logs, settings, live
    async fn overview(&self) -> Result<Overview>;
    async fn tasks(&self) -> Result<Vec<Task>>;
    async fn listeners(&self) -> Result<Vec<Listener>>;
    async fn libraries(&self) -> Result<Vec<LibraryConfig>>;
    async fn save_library(&self, edit: LibraryEdit) -> Result<LibraryConfig>;
    async fn scan(&self, library: &LibraryId, full: bool) -> Result<()>;
    async fn users(&self) -> Result<Vec<User>>;
    async fn save_user(&self, edit: UserEdit) -> Result<User>;
    async fn settings(&self) -> Result<Vec<SettingGroup>>;
    async fn set(&self, changes: &[SettingValue]) -> Result<()>;
    async fn browse(&self, path: &str) -> Result<Vec<ServerFolder>>;
    async fn events(&self) -> Result<EventStream>;
    // ...each with a NotSupported default, as Source's optional methods have
}

// on Source
fn admin(&self) -> Option<Arc<dyn Admin>> { None }
```

`admin()` returns `None` for local folders and for accounts that can't manage anything, so the app's one question is whether it got a handle. A `Setting` carries its key, label, help line, kind (switch, choice, number, text, list, schedule, server folder, ordered list) and value; library options use the same type. `User` carries what every server has (name, role, active, library access) plus the source's permissions as described switches. Jellyfin maps onto this: users with a policy of switches, libraries with folders and options, scheduled tasks, logs, a settings tree. Whatever a server lacks (backups, on some Jellyfin versions) `AdminCaps` hides.

### The app (`apps/rede`)

- `Route::Server(Section)`; views in `src/app/server/` (`overview.rs`, `libraries.rs`, `library_sheet.rs`, `users.rs`, `user_sheet.rs`, `backups.rs`, `logs.rs`, `settings.rs`), following the recipe in AGENTS.md (the `every_view_draws` and `every_view_names_its_controls` entries, a scene per section in `snapshots.rs`).
- Bridge methods for each call, scoped, returning `Msg::Server(..)`. A 403 means the account lost the right: say so plainly and ask the source again, which may take the place away.
- The socket runs only while the Server place is open, and stops on sign-out, account switch or when sync marks the account offline. Server-worker network failures use the app's existing connectivity handling; a successful retry sync resumes an open page. Its events repaint only when they change what's on screen. With the page closed, the sidebar's Server entry shows a dot for a running task or something needing attention, from the last poll.
- After a scan finishes, libraries change or a backup is restored, the account syncs (coalescing one catch-up pass when a sync is already running, without bypassing retry backoff), so the library the user sees catches up without waiting for the next sync.

### Server logos

The logos come from [selfh.st/icons](https://github.com/selfhst/icons), under CC BY 4.0, which asks for credit and a link to the licence. They go in `crates/shell/assets/servers/` with the licence beside them, credited in both apps' About and in the README. The SVGs are turned into PNGs once, when they're added (16, 32 and 64 pt at 1× and 2×), and the PNGs are committed, so the apps need no SVG renderer: `image` already reads PNG. The logos only ever name the server someone is connected to; they're never part of Ond's or Rede's own look.

Where they appear, in both apps through `kit::server_logo(kind, style)`:

- **The sidebar's Server entry** (Rede now; Ond when it can manage a server): the one-colour version in the sidebar's icon colour, so it sits with the other places' icons. The light or dark file is picked by theme.
- **Onboarding**: the kind tiles ("Where are your books?" / "Where's your music?") show the colour logos, with Ond's Jellyfin and Plex tiles marked as coming later. This is the biggest win: people recognise a logo faster than a name.
- **Settings › Sources** rows and the source switcher's menu: the colour logo, small, beside the source's dot. The dot stays: it's the source's colour, the logo is its kind.

A kind without a logo (a plain OpenSubsonic server, a local folder) keeps the icon it has now.

### The kit (`crates/shell::kit`)

New shared widgets, since Ond will want the same screens for a Navidrome or Jellyfin server later:

- `kit::server_logo`: a kind's logo, colour or one-colour for the theme, at the sizes above.

- `kit::described_setting`: draws one described setting with the form kit, including its lock when managed.
- `kit::schedule_field`: presets plus a cron expression, with the next run spelled out ("Next: tomorrow at 3:00").
- `kit::reorder_list`: drag to reorder, with ⌥↑/⌥↓ for the keyboard.
- `kit::folder_browser`: a path browser over a listing callback, with a typed path that's checked as you type. It doesn't know whose disk it's browsing; the caller titles it.
- `kit::log_view`: a virtualised monospace list with level colours, follow and pause.
- `kit::confirm_sheet`: what goes, what stays, the count, and optionally a name to type.

## Milestones

Each stage is a backend part (Codex Sol) and a UI part (Opus through Claude Code), reviewed by Claude, as before. Each is shippable on its own.

1. **Overview.** Server logos in the kit, onboarding and Sources rows (both apps); `abs::admin` read routes, `abs::realtime`, `sources::admin` with `AbsSource`'s implementation, `Source::admin`. The Server place with Overview (running tasks with Cancel, listening now, needs attention) and Scan per library. Done when an admin sees a scan start, run and finish live, and a non-admin account has no Server place.
2. **Libraries.** Create, edit, reorder and delete, the folder browser, described options, the schedule field, Remove items with issues. Done when a library can be made from a new folder on the server, scanned and deleted without the web page.
3. **Users.** The list, the user sheet with permissions, library and tag access, OpenID unlink, per-user listening. Done when a new family member can be given an account limited to one library.
4. **Backups, logs and settings.** Backups with download and restore, the live log, server settings with Undo. Done when an admin can back up, restore and read the logs of a test server without the web page.

Stages 1–2 are the minimum for the next beta; 3 and 4 follow, or come with it if they're ready.

Testing: every route against `JsonFake`, with payloads taken from a 2.37 server; the socket client against a scripted fake (connect, auth, an event, a token expiry, a dropped connection). Snapshots for every section, empty and full. TESTING.md gains a live pass on a *test* server: scan and cancel, make and delete a library, make a limited user and sign in as them, back up and restore, follow the log.

## Later

In rough order: editing books (the metadata form, matching with a field-by-field diff, covers, a chapter editor that uses Rede's player and snaps marks to silences, bulk edits across many books), uploads, a "needs attention" list for books (no cover, no ASIN, no chapters, likely duplicates), Jellyfin's admin through the same screens, and the settings left out above.

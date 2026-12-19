# Tubcal

Tubcal is a Rust desktop app for YouTube, anime, films, reading, news and mail.
It uses Slint for the interface, libmpv for playback and SQLite for local data.

[Desktop tour](https://shio-t0.github.io/Tubcal/) · [Releases](https://github.com/Shio-T0/Tubcal/releases) · [License](LICENSE)

## Build from source

Use a current stable Rust toolchain, a native compiler and libmpv development
files. On Debian or Ubuntu, install `build-essential`, `pkg-config`,
`libfontconfig1-dev` and `libmpv-dev`. For YouTube playback, install a recent
`yt-dlp` with its JavaScript challenge support and Node.js on your PATH.
Packaged desktop releases bundle the media tools.

```sh
cd desktop
cargo run --locked
```

On Linux, `./install.sh` from the repository root builds a release binary and
installs it for the current user. Run `./install.sh --uninstall` to remove that
binary and its menu entry. The installer leaves your data in place.

## Existing installations

Close any older Tubcal app and Python server before opening the same database.
Back up the whole data directory, including any SQLite WAL and SHM files.
The backend reads existing subscriptions, saved items, history, settings and
AniList credentials in place. It adds missing playback columns and leaves
unrelated tables intact. It does not uninstall a separately installed server
or disable old startup services.

| System | Default database directory |
| --- | --- |
| Linux | `$XDG_STATE_HOME/tubcal/data`, normally `~/.local/state/tubcal/data` |
| macOS | `~/Library/Application Support/Tubcal/data` |
| Windows | `%APPDATA%\Tubcal\data` |

For a different location, set `TUBCAL_DATA_DIR` to the **directory** containing
`tubcal.db`. On Unix the directory must belong to you and be private (mode
`0700`). New directories use that mode and the database uses `0600`. Use a
dedicated directory. A debug build also checks the checkout's `data/tubcal.db`
if there is no installed database or explicit override. A release build uses
only the installed location or your override.

The Android, terminal and web clients and their Python API have been retired.

## Optional YouTube sign-in

YouTube playback starts out anonymous. To use an account, install Firefox
and choose **Settings → Videos → YouTube account → Sign in**. Sign in on
Google's page, wait for YouTube to show your account, then close the separate
Firefox window. Tubcal checks the session using the subscriptions feed once.
It does not import subscriptions. [yt-dlp warns that using an account can
lead to restrictions](https://github.com/yt-dlp/yt-dlp/wiki/Extractors#exporting-youtube-cookies).

Use this window only for YouTube. Its Firefox profile, including your Google
session, stays in `youtube-login` inside the Tubcal data directory. Protect
that folder and any backups. Tubcal uses the saved session for playback only.
Browsing, comments and private mode stay anonymous. **Sign out** removes
the local profile and stops signed-in playback. Your usual Firefox profile
is separate.

## Backup video playback

Tubcal tries YouTube first. If a public video returns no playable formats,
the session expires, or playback still fails after retries, Tubcal can ask
[Invidious](https://docs.invidious.io/api/) and then
[Piped](https://docs.piped.video/docs/api-documentation/) for streams. The
two API requests share a 3.5-second timeout. Public servers can be offline
or decline requests. If neither provides a usable track, you can retry in
Tubcal or open the video on YouTube.

In **Settings → Videos → Backup playback**, you can switch this off or save
an HTTPS Invidious server address to use it exclusively. Clear the address
and save to restore the public defaults (`yt.chocolatemoo53.com` and
`pipedapi.kavin.rocks`). Each service contacted sees your IP address and the
video ID. Tubcal never sends your Google session to either service. Backup
playback is on by default and disabled in private mode. Tubcal skips the
lookup for videos identified as private, unlisted, or restricted.

## Privacy and network access

- The backend runs inside Tubcal. Settings, account operations, saved items
  and history have no HTTP API. The backend starts without listening on a port.
- Playback uses a loopback relay on an OS-selected port. Its temporary random
  paths map to individual registered media resources. The relay accepts only
  local GET and HEAD requests and checks the Host header. Paths expire after
  six hours at most. The listener closes with the app.
- To link AniList, use Settings and register the exact redirect shown there.
  The default is `http://127.0.0.1:5000/api/oauth/anilist/callback`.
  `TUBCAL_PORT` changes the callback port. A one-time state value ties the
  callback to your sign-in. The listener closes on completion, cancellation
  or a five-minute timeout. Mail uses its own account settings.
- The backend checks HTTPS destinations and redirects, rejects private network
  targets, and limits response sizes and timeouts. Its yt-dlp invocation
  ignores user configuration and plugins. The reader, news, films and mail
  modules have their own network clients. News can read a local feed you add.
- Tubcal sets no client-side request rate or per-site cooldown. Providers
  may still decline requests, including with HTTP 429. If playback workers
  are busy, additional connections wait for a worker.
- Anime Social shares identical reads and caches pages in memory for two
  minutes per account and query. On HTTP 429, it can show a matching feed,
  forum or people page up to 15 minutes old. If AniList gives a retry time,
  Social retries the first page once while the same view is still open.
- Online features contact their providers directly. Those services can see
  your network address and the requests they receive. Connected accounts
  receive changes you make. Linux live reminders run while Tubcal is open.
  Set `TUBCAL_UPDATES=0` to disable desktop update checks.
- Private mode or `TUBCAL_PRIVATE=1` suppresses new playback history, resume
  writes, history-based recommendations and automatic episode updates to
  AniList. It still allows network
  requests, image caching, explicit saves, settings changes and account actions.
- The database is **not encrypted**. It can contain AniList secrets and tokens.
  Protect your OS account, disk and backups. Treat diagnostic logs as private.

## Development and verification

The workspace contains the [desktop UI](desktop/src/) and its
[backend library](desktop/backend/src/). The path strings used by the UI are
in-process commands. The backend handles YouTube, AniList, episode sources,
shared images, saved items, subscriptions and watch progress. YouTube comments
are capped at 100 top-level comments and 100 replies per extraction. Episode
playback currently uses HiAnime and ZokoAnime. Provider availability can change.

Run these from `desktop/`. The usual tests use temporary profiles and local
fixtures. Relay tests require permission to bind a loopback socket.

```sh
cargo test --locked --workspace
cargo clippy --locked -p tubcal-backend --all-targets -- -D warnings
cargo fmt -p tubcal-backend --check
```

Optional public checks contact AniList and YouTube. Set `TUBCAL_TEST_YTDLP`
to an absolute executable path to include a video range request.

```sh
cargo test --locked -p tubcal-backend public_ -- --ignored
```

Run `tubcal-desktop --check-backend EMPTY_DIRECTORY` to open a fresh test
database without starting the UI, account sign-in or provider requests.
The directory must already exist and be empty. This check creates a database.

The [release workflow](.github/workflows/desktop.yml) builds and stages the
desktop binaries. Python is used by [bundle.py](desktop/bundle.py) during
packaging. The staged app contains the native executable, libmpv, media helpers
and license files. See [third-party notices](THIRD_PARTY_NOTICES.md).

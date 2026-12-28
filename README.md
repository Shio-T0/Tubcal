# Tubcal

Tubcal is an app for YouTube, anime, films, podcasts, reading, news and mail, on
Windows, macOS, Linux and Android. Each of these is a module: you pick the ones you
want, and only those are on your computer or phone.
The desktop app is written in Rust, with Slint for the interface, libmpv for playback
and SQLite for local data. The Android app is Kotlin and Jetpack Compose over the same
Rust ([On Android](#on-android)).

[Desktop tour](https://shio-t0.github.io/Tubcal/) · [Releases](https://github.com/Shio-T0/Tubcal/releases) · [License](LICENSE)

## Install

Download the installer for your system from
[Releases](https://github.com/Shio-T0/Tubcal/releases): `Tubcal-Setup.exe` for
Windows, `Tubcal-Mac.pkg` for Macs with Apple Silicon,
`Tubcal-Linux.AppImage`, or `Tubcal-Android.apk` for a phone. It contains the window, the settings and what every
module shares, and no module.

The first time Tubcal opens, it lists the modules with their sizes. Tick the
ones you want and it downloads those.

| Module | What it does | Also brings |
| --- | --- | --- |
| Videos | The YouTube channels you follow, search, live streams | the player, libmpv, yt-dlp and Node.js |
| Anime | What's airing, your AniList, episodes | the player, libmpv, the AniList account |
| Films | A catalogue, your watchlist and diary, free films, your own files | the player, libmpv |
| P2P film streams | Films from other people's computers (BitTorrent) | Films |
| Read | Manga, webtoons and web novels | the AniList account |
| Podcasts | The shows you follow, marks, episodes kept offline | libmpv |
| News | Feeds laid out as a paper, with a reader | |
| Mail | Proton Mail, Gmail, Outlook or any IMAP account, with a viewer and quick editor for pictures | |
| Chat | Encrypted conversations over Matrix, on any server | libmpv |
| Minigames | Chess with friends, against the computer, and puzzles | |
| Assistant | A local AI to write or talk to, which looks things up in your other modules | its speech library; the model you pick |
| Phone | Links Tubcal on your phone: your things stay the same on both, and the phone can ask the Assistant | |

- **Settings → Modules** adds a module while Tubcal runs, or takes one off.
  Taking one off starts Tubcal again and deletes its files, and the shared parts
  nothing else uses. It asks whether to delete what the module kept (your
  watchlist, your place in books and so on) or leave it for later.
- Without Videos, YouTube links and trailers in other rooms open in your browser.
- Without P2P film streams there is no BitTorrent code on the computer. Direct
  streams, Internet Archive films and your own files still play.
- An update brings the new version of the modules you have. Coming from version
  1.16 or earlier, which had everything, Tubcal asks once and ticks the rooms you
  have used.

To choose from a script, run the program with `--modules` and a list. It
downloads them, removes any others and ends without opening a window:

```sh
./Tubcal-Linux.AppImage --modules videos,news     # or all, or none
```

The names are `videos`, `anime`, `films`, `p2p`, `read`, `podcasts`, `news`,
`mail`, `chat`, `games`, `assistant` and `phone`. On Windows the program is `%LOCALAPPDATA%\Tubcal\current\Tubcal.exe`, and
on a Mac `/Applications/Tubcal.app/Contents/MacOS/Tubcal`.

Modules are kept outside the program, in the folder below. Each comes from the
same GitHub release as the program and is used only if its size and SHA-256 match
the list inside the program.

| System | Modules |
| --- | --- |
| Linux | `$XDG_DATA_HOME/tubcal/modules`, normally `~/.local/share/tubcal/modules` |
| macOS | `~/Library/Application Support/Tubcal/modules` |
| Windows | `%LOCALAPPDATA%\Tubcal\modules` |

## On Android

Open `Tubcal-Android.apk` on a phone with Android 10 or later and a 64-bit ARM
processor. Android asks whether your browser may install apps. Tubcal then lists its
modules, the same ones as on the computer, and installs those you pick. Each is an APK
of its own that Android adds to Tubcal, so a module you left out isn't on the phone.
**Settings → Modules** adds one or takes one off.

Tubcal looks for updates itself, in the same GitHub releases, and downloads them on
Wi-Fi unless you allow mobile data. On Android 12 and later they go in by themselves while
Tubcal is closed; older versions ask you first. Android accepts only updates signed with the
same key as the copy you have.

These differ from the computer:

- Videos come through [NewPipeExtractor](https://github.com/TeamNewPipe/NewPipeExtractor)
  and play in Android's own player, so there's no yt-dlp and no libmpv.
- The Assistant runs on your computer. The phone sends it what you write or say, and
  what it opens or plays for you opens on the phone.
- Films has no catalogue of your own server's and no lookup on YTS.
- Mail can use Proton Mail only through Proton Mail Bridge on a linked computer.

### Link the phone and the computer

Add the **Phone** module on the computer, open **Settings → Phone** there and press
**Link a phone**. On the phone, add the **Computer** module, open **Settings → Computer** and
point the camera at the code, or type it.

- What you follow, save and stop in the middle of is then the same on both: channels,
  feeds, podcasts, books, your watchlist, and your place in videos, films and episodes.
  They're brought in step whenever both are on. Sign-ins to Mail and Chat are never copied.
- The two talk directly where they can, at home or over the internet, and otherwise
  through one of [iroh](https://www.iroh.computer)'s public relays. Everything between them is encrypted
  with keys only the two have. A relay sees both internet addresses and how much passes, but not what.
- On the computer, each phone has switches for keeping things in step, asking the
  Assistant and reaching Proton Mail Bridge (off at first). Unlinking on either side
  ends it at once.

## Build from source

Use a current stable Rust toolchain and a native compiler. On Debian or Ubuntu,
install `build-essential`, `pkg-config`, `libfontconfig1-dev` and
`libasound2-dev`. To play
anything, have libmpv installed (`libmpv2` on Debian or Ubuntu, `mpv` on Arch).
For YouTube playback, install a recent `yt-dlp` with its JavaScript challenge
support and Node.js on your PATH.

```sh
cd desktop
cargo build --locked
cargo run --locked
```

A build from the repository uses the modules built beside it. To leave some out,
name the ones you want: `TUBCAL_MODULES=videos,news cargo run --locked`. Build the
whole workspace each time. A module fits only the core it was built with, and
`cargo build -p` with one package builds a slightly different core.

On Linux, `./install.sh` from the repository root builds Tubcal and installs it
for the current user. It asks which modules you want, or takes them as
`./install.sh --modules videos,news`, and compiles only those. Run it again with
another list to add or remove some. `./install.sh --uninstall` removes the program
and its menu entry. Your data stays in place.

### The Android app

It needs a JDK (17 or later), the Android SDK with the NDK version named in
`android/buildSrc/src/main/kotlin/Tubcal.kt`, and Rust's `aarch64-linux-android` target
(`x86_64-linux-android` for an emulator).

```sh
cd android
ANDROID_HOME=~/Android/Sdk ./gradlew assembleDebug -Ptubcal.abis=arm64-v8a
tools/put.sh          # onto the phone adb sees, with every module
```

A debug build installs beside a released one. `tools/key.sh` makes the key releases are
signed with.

## How it's put together

`desktop/` is one Cargo workspace.

- `app` is the program itself, a few lines that start the core.
- `core` is a library with the window, the sidebar, Settings, Saved, pictures,
  updates and the list of modules (`src/catalogue.rs`). `src/shell.rs` has the
  `Module` trait: what a module can put in the window and what it is told.
  `src/modules.rs` downloads, checks, opens and removes modules.
- `backend` is the database and the checked web client. It is part of the core.
- `modules/<name>` is a library each. The rooms are `videos`, `anime`, `films`,
  `read`, `podcasts`, `news`, `mail`, `chat`, `games` and `assistant`; `phone` links a phone;
  `p2p` adds to Films; `player` and
  `anilist` are shared by the rooms that need them. A module depends on the core
  and never on another module. They reach each other through the core
  (`core/src/player.rs`, `shell::all()`).
- `mpv` is the binding to libmpv, which is opened while Tubcal runs.
- `vendor/i-slint-compiler` is Slint's compiler with a small change that lets a
  module's pages share the core's window and settings. `vendor/README.md` says
  what changed and how to redo it for a new Slint version.
- `link` is the line between a computer and a phone: the code that links them, the
  encrypted connection and what keeps both in step. Both apps use it.
- `vendor/iroh` is iroh with one constant made a function, so that Minigames and Phone can be
  built for Windows.

`android/` is the phone's app: `app` is its core (Today, Saved, Settings, updates and the
list of modules), `rooms/<name>` a module each, and `parts/` what rooms share. `native/<name>` is the
Rust under a room. Those crates belong to the desktop's workspace and compile the desktop
module's own files, apart from its interface, so both apps read a feed or a mailbox with the
same code.

To add a module, create its folder in `modules/`, add it to
`core/src/catalogue.rs`, and return a `Module` from its `tubcal_module` function.
`bundle.py` packs every folder it finds there.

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

The terminal and web clients, the older Android app and their Python API have been retired.

## Podcasts

Find a show by name, subject or person in **Podcasts → Find**, or paste its
feed's address. To bring shows from another podcast app, export an OPML file
there and choose **Bring an OPML file**. Tubcal can write one too.

The first page has the episode to go on with, new episodes by day and what's up
next. Open an episode to see it by itself: the horizon is the episode from start
to end, and you can drag along it. The panel beside it has the show's notes,
chapters, the transcript if the show publishes one, and the moments you marked.

- Press `m` while listening to mark a moment. The mark starts five seconds
  before you pressed, and you can write a note with it. **Moments** lists them
  all.
- Speed, skipping silences, evening out voices and seconds to skip at the start
  or end are set for each show, on its page.
- Episodes stream. **Keep** saves one in `podcasts/` beside the database, and a
  show can keep its newest episodes by itself.
- Skipping silences and evening out voices need libmpv built with FFmpeg's
  `silencedetect` and `speechnorm` filters. The library in the macOS package has
  neither, so those two switches do nothing there and Tubcal says so.

Shows, episodes, your place in each, the queue, marks and transcripts are in
`tubcal.db`. The keys are under **Settings → Keys**.

## Chat

Chat is a client for [Matrix](https://matrix.org), an open network of chat
servers. You need an account on a Matrix server; Tubcal doesn't make one. Give
your address (`@you:example.org`) or your server's name, then sign in with your
password or on the server's own page. You can add several accounts, and their
conversations are shown together.

One-to-one chats are slips of paper on two sides. Groups are one column with the
names in the margin. **Settings → Chat** can use either for everything, and can
move the list of conversations to the right.

- Messages can be answered, edited, reacted to and deleted. You can name people
  with `@`, send files, pictures and voice messages, and use Markdown.
- **New conversation** finds people, makes groups and lists a server's public
  rooms. Spaces are in the sidebar.
- **Recovery key**: make one when Tubcal offers it, and keep it outside this
  computer. If you lose every device you're signed in on, it is the only way to
  read earlier encrypted messages.
- **Confirm this device** after you sign in to an account you already use, from
  another device or with the recovery key. Until then, people who only write to
  confirmed devices can't reach it.
- To make sure of somebody, open their card and compare seven pictures with them,
  in person or over a call. If their identity changes later, Tubcal warns you and
  holds your messages to them until you have looked at their card.
- There are no voice or video calls, and replies in a thread are shown in the
  conversation itself.

Chat encrypts your messages, keys and sign-ins on this computer. Your own Matrix
address can still be read in its files. The key is in the desktop's keyring or
Windows' Credential Manager. Without either, it is in a file that only your account
can read. In **Settings → Chat → The lock** you can use a passphrase
instead, which Tubcal then asks for each time it starts.

## Minigames

Chess is the first game here. You can play a friend in three ways:

- **With a code.** Tubcal makes a code of 16 letters and digits, you send it to
  your friend, and they type it in their Tubcal. Nobody needs an account. Moves
  travel while you both have Tubcal open; otherwise the game waits, and goes on
  when you're both back.
- **Through Chat**, in an encrypted conversation of two. The invitation is a message in it, and the
  moves are encrypted messages that don't show. You needn't be online at the
  same time. Both of you need the Chat module.
- **On Lichess.** Link your account in the browser and challenge a friend by
  name. They can play in any browser or in Lichess's app. The games are casual
  and don't count for a rating.

The computer plays at eight levels, from very gentle to its best, and works
offline. There are 2,134 puzzles of one to three moves.

Finished games stay in the list. **See where it turned** has the computer go
through the moves, and each gets a sign like the ones on chess.com: brilliant,
great, best, excellent, good, book, inaccuracy, mistake, missed chance or blunder.
Choose a move to see its sign on the board and the best move as a green arrow. If
there's something to say about it, a note beside the piece says it. A game can also be
copied as PGN.

Drag a piece, click it and then its square, or type the move (`e2e4`). The arrow
keys step through the moves. A right click marks a square in red, and dragging with
the right button draws an arrow. A left click on the board clears them. **Settings → Minigames** has the board's letters, the
marks for where a piece can go, the sound and the garden behind the board.

## Assistant

The Assistant answers questions with an AI model that runs on your computer. It
can look through your other modules for the answer: "When is my flight?" finds the
booking in Mail, and "What's new?" asks every module. Under an answer are the
things it came from; click one to open it.

**Setting it up.** The first time you open it, it asks three things:

- The language you speak with it (31 to choose from).
- The model. If you have [Ollama](https://ollama.com), the models already in it are
  listed. Otherwise pick one to download, from 2.7 to 17.5 GB; the one that suits
  your computer is marked. Without Ollama, Tubcal downloads a copy for itself (1.8 GB on
  Linux), which needs no administrator, runs only while Tubcal is open, and goes when
  you take the module off.
- Whether you want to talk with it. The speech models are 180 to 620 MB.

A graphics card with 6 GB or more, or a Mac with Apple Silicon, answers in a second
or two. Without one, choose the small model.

**Talking.** Press Space and speak. It notices when you've finished, answers aloud
and listens again. Speak over it to stop it. The conversation ends when you press
Space or say nothing for 15 seconds, and the microphone is closed the rest of the time.
In **Settings → Assistant** you can switch on "Hey Tubcal", which starts a conversation from any
page. The microphone then stays open while Tubcal runs.

**Hearing English better.** **Settings → Assistant → Hearing** has a second model for
English, "More accurate". It gets more words and names right, most of all in a noisy room.
It is a 482 MB download and takes about 1 GB of memory while you talk. The standard one is
used until it has arrived. The one you don't use stays on the computer until you press
"Delete what isn't used" on the same page.

**What to ask.** Say "open", "show me" or "play" with a name or a page: "open Frieren",
"show me the anime of winter 2026", "open the mail settings", "play episode 3 of Cowboy
Bebop", "open the newest Veritasium video". It also looks things up that aren't on your
computer: AniList for anime ("romance from 2023", "who voices Spike Spiegel in English",
"like Mushishi"), Wikipedia for films ("Swedish drama films", "films by Akira Kurosawa from
the 1950s", "free films with Buster Keaton"), YouTube, Apple's podcast directory, and the
sites Read has. It can't change your anime list or scores.

It controls what's playing ("pause", "jump to 0:38", "go back ten seconds", "minimize the
video", "close it") and reads your own lists aloud or in writing: the channels you follow,
your anime by shelf, your film watchlist, your podcasts, what you watched. "The next episode
of One Piece" is the next one you haven't seen. "Open that story" or "open the second one"
means something it just told you about. A name that was heard wrong is compared with the
names in your own rooms, so "nine lana" finds 9Lana. If it still gets a name wrong, say
only the name again.

A video or episode that plays is paused while you talk and goes on afterwards.

**What it may do.** It reads your modules, and opens, plays or saves something when
you ask. It sends an email or a chat message only after showing it to you and getting a
yes. After it has read your mail or chats, it also asks before it searches a site
on the web. **Settings → Assistant** has a switch for each module. One that is switched off
or not installed isn't mentioned to the model at all.

A local model makes mistakes, small ones more often. Check what matters in the
source under the answer.

Speech recognition in Japanese, Korean, Arabic and Vietnamese is powered by Moonshine AI,
whose licence covers personal use; a business has to register with them.

## Films catalogue

Open a film in **Films → Search**. **Watch** starts or resumes an available
Stremio stream in one click. Tubcal prefers direct video, then picks the
best resolution within your film quality setting. If only **P2P** streams
are available and you have the P2P film streams module, Watch can start a
transfer that reveals your IP address to peers. Without that module Tubcal
plays only direct video. Only stream films you have permission to watch.

Use the **arrow beside Watch** to compare qualities, languages, codecs and
sizes before starting a stream. Closing the menu during a lookup cancels
automatic playback. Trailers, local files and Archive copies have their
own controls.

Tubcal checks your catalogue by IMDb ID even for films opened from
Wikipedia. Watch uses a Stremio result already on the page or sends the
film's IMDb ID to your selected add-on. If the add-on offers no supported
stream, fails or takes longer than six seconds, Tubcal shows existing
choices or asks Tubcal's built-in Rust YTS provider for qualities.
YTS playback always requires a selection. Clicking Watch again retries
Stremio. Both lookups run in Rust without Node.js, MongoDB or a running
Stremio app.

### Disable peer-to-peer playback

To have no peer-to-peer code at all, leave the P2P film streams module out or
take it off in **Settings → Modules**. To keep the module and pause it, turn on **Settings → Films → Streams → Disable P2P** to stop active
peer transfers, hide torrent choices and skip YTS. The setting persists
across restarts. It starts off so existing profiles keep their current
playback options. Turning it off again restores peer choices the next
time you open a film.

With P2P disabled, Watch can still start a direct Stremio stream. The
arrow lets you select direct video from the catalogue. Local files,
Internet Archive films and subtitles remain available. Your selected
add-on still receives the film's IMDb ID during a lookup, and a direct
video host can see your IP address.

### Choose the Stremio add-on

The default is **Public Domain Movies** from the
[official Stremio add-ons](https://github.com/Stremio/stremio-official-addons/blob/master/index.json).
To change it, open **Settings → Films → Streams**, paste a trusted HTTPS
or `stremio://` manifest link ending in `/manifest.json` and click **Save**.
Clear the field and save to restore the default. Tubcal checks that the
manifest offers movie streams by IMDb ID. It uses this one add-on without
signing into your Stremio account.

Custom links are masked on screen and stored in plain text in the local
`films.json`. To keep a private configuration link out of that file, set
`TUBCAL_STREMIO_ADDON_URL` in the environment. It overrides the setting.
Use public HTTPS endpoints without redirects, URL credentials, query
strings or fragments.

The player supports [Stremio stream entries](https://github.com/Stremio/stremio-addon-sdk/blob/master/docs/api/responses/stream.md)
with public HTTPS media URLs or torrent info hashes. It respects an
explicit video file index and attached subtitles. Browser links, archives
and streams requiring custom proxy headers are skipped.

### Film subtitles

Open **Subtitles** in the player to choose an embedded track, select
**Off**, or **Load subtitle file…** to attach an SRT, VTT, ASS or SSA file
up to 8 MiB. **Settings → Subtitles** controls the preferred language,
visibility and appearance. Track availability varies by stream.

Tubcal can also read SRT and WebVTT subtitles included in peer transfers.
It selects up to 16 files, each up to 2 MiB, with a combined budget of
64 MiB including extra pieces. They share the video's temporary storage.

Catalogue records and individual streams can include a `subtitles` array
of objects with `url`, `lang` and `label` fields. These tracks are marked
**Online** and fetched only when selected. The subtitle host can see your
IP address. Use public HTTPS URLs serving UTF-8 SRT or WebVTT up to 2 MiB.

### Connect a catalogue

Open **Settings → Films → Movie catalogue** and save either a full path to
a Popcorn API `movies.json` export or a running `movie_api` server's base
address. Tubcal checks the source before saving it. The Rust desktop app
can search, filter and sort an export directly without Node.js or MongoDB.
It accepts a JSON array or one movie per line, up to 128 MiB and 250,000
distinct films. Each record
needs a title and an IMDb title ID in `imdb_id` or `_id`.

With the field empty, Tubcal checks for `movies.json` in its state directory
(the parent of the default database directory), then `movie_api/tmp/movies.json`
in debug builds, then `http://127.0.0.1:5000`. Use a different port if you
also need the AniList sign-in callback on port 5000. Remote servers require
HTTPS. `TUBCAL_MOVIE_API_URL` or `TUBCAL_MOVIES_FILE` overrides the saved
setting, with the URL taking priority.

The catalogue feeds **Films → Tonight → Trending now** and **Search**.
Server mode sends searches and filters to `/movies/{page}` and reads details
from `/movie/{imdb_id}`. Wikipedia search stays available separately.
Catalogue entries use IMDb IDs for lists and progress, so a Wikipedia entry
for the same film can have different marks. Tubcal also matches local files
by title and year.

Use the **arrow beside Watch** to play a stream from your catalogue.
Peer counts reported by the API can be stale. The player remembers your
position across sources.

- Tubcal reads the API's `torrents[language][quality].url` entries. It also
  accepts a `streams` array of objects with `url`, `quality`, `language` and
  optional `provider` fields. Direct video and HLS (`.m3u8`) URLs must use
  public HTTPS. The catalogue itself can still run on localhost.
- For v1 magnets and HTTPS torrent files, Tubcal uses public DHT peer
  discovery. It ignores supplied tracker addresses and disables uploads.
  Private torrents and sources without reachable peers won't play.
  Starting a P2P stream reveals your IP address to other peers, including
  when Watch selects the stream automatically.
- Tubcal streams the requested video in a torrent, or the largest supported
  video if the source specifies no index. It checks for
  enough free space for the video, subtitles and their boundary pieces
  plus 128 MiB.
  The player writes to an anonymous temporary file. Closing the player or
  switching films cancels the transfer and releases the temporary data.
  Browsing the catalogue never starts a peer transfer.

### Films security and privacy

Choose a catalogue you trust. A server receives your searches, filters
and requested IMDb IDs. Automatic discovery can select a local service on
port 5000. Set a specific address or export path to pin the source. A local
export keeps catalogue queries on your computer. Artwork and streams still
contact their hosts, which can see your IP address even in private mode.

Tubcal checks media destinations and rewrites HLS resource URLs for its
loopback relay. Relay links for a film expire with the playback session.
Direct video and torrent files open with mpv's external references disabled.
P2P metadata and video connections filter private network addresses.
Public DHT discovery still sends network traffic and exposes the requested
content identifier. Keep mpv and its decoders updated. A valid stream address
doesn't establish the origin or safety of the media.

The [Popcorn API server](https://github.com/popcorn-official/popcorn-api)
is an optional, separate project. Tubcal ships the Rust provider and works
without a server checkout. If you run a catalogue server, restrict access
to its logs and exports. Keep credentials and private links out of exports.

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
two API requests share a five-second timeout. Tubcal tries up to three
encodings per backup track at startup. If Invidious lists streams but
playback fails to start, Tubcal can still try Piped.

In **Settings → Videos → Backup playback**, you can switch this off or save
an HTTPS Invidious server address to use it exclusively. The server must
allow anonymous access to its video API and media streams. A server that
works in a browser may require sign-in for its API. Clear the address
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
  ignores user configuration and plugins. The reader and Wikimedia clients
  also check the public addresses they connect to over HTTPS. If you have
  configured a proxy for these clients, the proxy resolves destinations.
  News can read a local feed you add.
- A search in Podcasts sends its words and your chosen country to Apple's
  podcast directory, without an account or key. Feeds, pictures, transcripts
  and episodes come from each show's own hosts, which can see your network
  address and which episode you play. Many shows count downloads through other
  companies' redirects in the episode's address; Tubcal follows them. What you
  listen to, mark and write is not sent anywhere.
- Chat talks to your account's Matrix server, over HTTPS. As you sign in, it also
  asks the website your address is named after where that server is.
  In an encrypted conversation the servers can't read messages or files. They do
  see who is in it, when each one writes, and how much. Reactions, room names,
  topics and pictures are not encrypted; this is how Matrix works. By default
  Tubcal tells nobody that you're online, writing or have read a message, sends
  messages only to devices their owner has confirmed, removes place, time and
  camera from the pictures and videos it can clean, makes no link previews, and
  leaves the message out of notices. A file you open goes to a private temporary
  folder until Tubcal closes.
- A chess game with a code is an encrypted connection between the two computers.
  Your friend can see your network address. To find each other, both use the
  public servers of [iroh](https://iroh.computer), which see your address and
  Tubcal's key for these games, and pass the connection on if the two computers
  can't reach each other directly. They can't read the moves. Tubcal contacts them
  only while you have such a game or an invitation. In a game through
  Chat, the servers see that messages are sent, as in any encrypted conversation.
  While a Lichess account is linked, Tubcal stays connected to lichess.org, which
  sees those games. Its key can play and handle challenges, and unlinking
  cancels it. Games against the computer and puzzles use no network.
- The Assistant's model, hearing and voice run on your computer, and what you say to
  it is not sent anywhere. Setting it up downloads the speech models and Tubcal's own Ollama
  from GitHub, and the model from ollama.com. A search it makes on a site for
  you sends that site the words. The sound from the microphone is not kept. Conversations are
  kept in your profile until you delete them; the last 400 stay. A private session
  keeps none. If you point `OLLAMA_HOST` at another computer, Tubcal ignores it.
- A phone and a computer are linked by a code that works once, for ten minutes, and get to know
  each other's lasting keys through it. From then on the computer answers only the phones it
  knows. It listens while a phone is linked or a code is shown, and stays connected to
  one of iroh's relays then, which sees its internet address. A phone you unlink is turned away. Nothing
  is kept in step while either side has a private session.
- On the phone, a sign-in to Mail, Chat, AniList or Lichess is encrypted with a key that Android's keystore
  holds. Android's backup leaves Tubcal's data out.
- On Unix, Tubcal creates private profile and cache files with mode `0600`.
  Settings, film records and mail credentials are written to a separate
  temporary file before replacing the previous one. Protect the profile
  and its backups, especially if mail uses the file-based credential store.
- Outlook sign-in requires a matching one-time browser response on the local
  callback port. Mail saves potentially executable attachments through a
  file picker. Saving a file does not establish that it is safe to open.
- A picture downloaded from a mail is the file that was sent, with whatever
  place, time and camera it carries. An edited copy leaves those out, and
  nothing remains under a part you covered.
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

The workspace contains the [core](desktop/core/src/), its
[backend library](desktop/backend/src/) and the [modules](desktop/modules/). The
path strings used by the UI are in-process commands. The backend handles
shared images, saved items, settings and watch progress, and each module adds its
own requests: YouTube, AniList, episode sources and so on. YouTube comments
are capped at 100 top-level comments and 100 replies per extraction. Episode
playback currently uses HiAnime and ZokoAnime. Provider availability can change.

Run these from `desktop/`. The usual tests use temporary profiles and local
fixtures. Relay tests require permission to bind a loopback socket.

```sh
cargo test --locked --workspace
cargo clippy --locked -p tubcal-backend --all-targets -- -D warnings
cargo fmt -p tubcal-backend --check
```

### Dependency review

The desktop and backend use the same bundled SQLite. The lockfile uses
`libsqlite3-sys` 0.39.1, which includes the fix for
[RUSTSEC-2026-0459](https://rustsec.org/advisories/RUSTSEC-2026-0459.html).

Two indirect dependencies still have [RustSec advisories](https://rustsec.org/advisories/).
Recheck their usage when updating the torrent library or installer.

- `librqbit-utp` uses `ringbuf` 0.4.8 for bytes. The
  [reported failure](https://rustsec.org/advisories/RUSTSEC-2026-0293.html)
  requires a panicking element destructor, which a byte does not have.
- Velopack 1.2.161 uses `zip` 8.6.0 with the Deflate feature. Its Rust
  bundle reader uses indexed entries. The reviewed code does not call
  the [affected extraction methods](https://rustsec.org/advisories/RUSTSEC-2026-0369.html)
  or enable the [legacy decoders](https://rustsec.org/advisories/RUSTSEC-2026-0547.html)
  or AES feature.

### Optional checks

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
packaging. It stages the core that the installers carry and a zip for each
module and shared part. `bundle.py check` then starts the staged program with no
module, with one, and with all of them, and checks what is on the disk each time. See [third-party notices](THIRD_PARTY_NOTICES.md).

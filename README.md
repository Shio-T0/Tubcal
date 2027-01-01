# Tubcal

Tubcal is an app for YouTube, anime, films and series, podcasts, reading, news, mail and
your calendars, on Windows, macOS, Linux and Android. Each of these is a module: you pick the ones you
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

[CHANGELOG.md](CHANGELOG.md) has what changed in each version.

| Module | What it does | Also brings |
| --- | --- | --- |
| Videos | The YouTube channels you follow, search, live streams | the player, libmpv, yt-dlp and Node.js |
| Anime | What's airing, your AniList, episodes | the player, libmpv, the AniList account |
| Films & Series | Films and series from Stremio add-ons, free films, your own files | the player, libmpv |
| P2P streams | Films and series from other people's computers (BitTorrent) | Films & Series |
| Read | Manga and webtoons: found on AniList, read from [sources you add](#where-read-gets-its-manga) or your own files | the AniList account |
| Podcasts | The shows you follow, marks, episodes kept offline | libmpv |
| News | Feeds laid out as a paper, with a reader | |
| Mail | Proton Mail, Gmail, Outlook or any IMAP account, with a viewer and quick editor for pictures | |
| Calendar | Google, iCloud, Outlook, Notion and other calendars together, with tasks and reminders | |
| Chat | Encrypted conversations over Matrix, on any server | libmpv |
| Calls | Voice and video calls in Chat, for two or a group, with your screen if you share it | Chat |
| Minigames | Chess with friends, against the computer, and puzzles | |
| Assistant | A local AI to write or talk to, which can search your other modules | its speech library; the model you pick |
| Phone | Links Tubcal on your phone, to sync the two and use the Assistant from the phone | |

- **Settings → Modules** adds a module while Tubcal runs, or takes one off.
  Taking one off starts Tubcal again and deletes its files, and the shared parts
  nothing else uses. It asks whether to delete what the module kept (your
  watchlist, your place in books and so on) or leave it for later.
- Without Videos, YouTube links and trailers in other rooms open in your browser.
- Without P2P streams there is no BitTorrent code on the computer. Direct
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
`mail`, `calendar`, `chat`, `calls`, `games`, `assistant` and `phone`. On Windows the program is `%LOCALAPPDATA%\Tubcal\current\Tubcal.exe`, and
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
You can add or remove modules in **Settings → Modules**.

Tubcal gets updates from the same GitHub releases and downloads them on Wi-Fi unless you
allow mobile data. On Android 12 and later they install automatically while Tubcal is
closed. Older versions ask you first. Android accepts only updates signed with the
same key as the copy you have.

These differ from the computer:

- Videos come through [NewPipeExtractor](https://github.com/TeamNewPipe/NewPipeExtractor)
  and play in Android's own player, so there's no yt-dlp and no libmpv.
- The Assistant runs on your computer. The phone sends it what you type or say. Anything it
  opens or plays for you opens on the phone.
- Proton Mail works only through Proton Mail Bridge on a linked computer.
- Calendar rings its reminders with Tubcal closed too, and is used by touch ([how](#on-the-phone)).

### Link the phone and the computer

On the computer, add the **Phone** module, open **Settings → Phone** and press
**Show code**. On the phone, add the **Computer** module, open **Settings → Computer** and
scan the code or type it.

- Linking syncs what you follow and save, your place in videos, films, series, anime and
  books, and the calendars that don't come from an account. It happens whenever Tubcal is open on
  both. Sign-ins to Mail, Chat and your calendars' accounts are never copied.
- The two talk directly where they can, at home or over the internet, and otherwise
  through one of [iroh](https://www.iroh.computer)'s public relays. Everything between them is encrypted
  with keys only the two have. A relay sees both internet addresses and how much passes, but not what.
- On the computer, each phone has switches for sync, the Assistant and Proton Mail
  Bridge (off at first). You can unlink on either side, and it takes effect immediately.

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
  `read`, `podcasts`, `news`, `mail`, `calendar`, `chat`, `games` and `assistant`; `phone` links a phone;
  `p2p` adds to Films & Series and `calls` to Chat; `player` and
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

Search for a show by name, subject or person in **Podcasts → Search**, or paste its
feed's address. To move shows from another podcast app, export an OPML file
there and choose **Import OPML**. Tubcal can export one too.

The first page has the episode you were listening to, new episodes by day and what's up
next. Open an episode for its own page: the horizon is the episode from start
to end, and you can drag along it. The panel beside it has the show's notes,
chapters, the transcript if the show publishes one, and the moments you marked.

- Press `m` while listening to mark a moment. The mark starts five seconds
  before you pressed, and you can write a note with it. **Moments** lists them
  all.
- Speed, skipping silences, evening out voices and seconds to skip at the start
  or end are set for each show, on its page.
- Episodes stream. **Download** saves one in `podcasts/` beside the database, and a
  show can download its newest episodes automatically.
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

One-to-one chats use bubbles. Groups are one column with the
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
- To verify someone, open their profile and compare seven pictures with them,
  in person or on a call. If their identity changes later, Tubcal warns you and
  holds your messages to them until you have reviewed the change.
- Replies in a thread are shown in the conversation itself.

**Calls** is a module of its own. With it, the phone and the camera at the top of a
conversation start a voice or a video call, with one person or a group, and you can share
your screen or a window. Without it, Chat still says who's calling.

- Your account's server has to offer calls (it needs LiveKit beside it). matrix.org and several
  others do; if yours doesn't, Tubcal says so.
- The others can use Tubcal, Element X, or Element on the web with Element Call. Tubcal doesn't take the
  older kind of call that Element also had, but tells you when somebody tries one. Somebody whose Element
  Call is set to its experimental Matrix 2.0 mode isn't in the same call as you.
- In an encrypted conversation the call is encrypted from end to end. Somebody whose device isn't
  confirmed by its owner can't hear you, and Tubcal says who, unless you allow such devices in
  **Settings → Chat**.
- Tubcal on Android shows that a call is going on, but can't join it yet.

Chat encrypts your messages, keys and sign-ins on this computer. Your own Matrix
address can still be read in its files. The key is in the desktop's keyring or
Windows' Credential Manager. Without either, it is in a file that only your account
can read. In **Settings → Chat → Lock** you can set a passphrase
instead, which Tubcal then asks for each time it starts.

### Anime in Chat

With the Anime and Chat both installed, you can send somebody an anime, a character, a voice actor or other
staff, a studio, or your AniList profile. Press **Share** on its page, or the television beside where you write in a
conversation. Somebody without Tubcal gets a message with the link to AniList.

**Watch together** starts a watch party:

- The invitation goes to an encrypted conversation, with one person or a group. The episode starts when
  somebody accepts, and others can join while it plays. An invitation is good for 12 hours.
- What anybody does in the player happens for everyone: pausing, skipping, the speed, another episode or
  another anime. Subtitled or dubbed, the quality, the subtitles and the volume are each person's own.
- When the video has to load for one person, all wait. After 20 seconds the others can go on without them.
- You can go anywhere in Tubcal meanwhile. If you play something else, the others go on, and **Return** brings
  you back to where they are. To close the episode while others watch, leave the party.
- The **Party** tab in the player shows who's there and the conversation's messages.
- Everybody needs Tubcal on a computer with both modules. Each plays the episode from their own source, and
  it counts on their own AniList as usual. The phone can't join yet.

## Calendar

Calendar shows all your calendars together, by day, week, month or year, or as a list. The
sidebar switches each one on and off. The colour of an event is its calendar's.

A calendar can be without an account, or come from one of these. You add them in
**Settings → Calendar**, on the computer and on the phone each by itself:

| From | How you connect it | |
| --- | --- | --- |
| Google Calendar | You register Tubcal with Google once, for free (some five minutes; the page has the steps), then sign in | both ways |
| iCloud, Fastmail | An app password | both ways, with tasks where the server keeps them |
| Nextcloud and other CalDAV servers | The server's address, your name and password | both ways, with tasks where the server keeps them |
| Outlook | A free registration with Microsoft, then a sign-in | both ways |
| Notion Calendar | A sign-in; it brings the calendars you've connected in Notion Calendar | both ways |
| Proton Calendar, holidays, any `.ics` or `webcal` address | The address, for Proton from its **Share with anyone** | read only |

If you'd rather not register with Google, add the calendar's **Secret address in iCal format** as an address:
you can then read it, but not change it.

A calendar without an account is only on the device where you made it. If your phone and computer are
linked, it's on both.

Tubcal keeps a copy of each calendar, so you can look and change things without a connection.
Your changes go out a few seconds after you make them, and it looks for others' every five minutes.

- **Adding.** Press `n` and write a line: "dentist tuesday 3pm", "trip fri to sun", "choir every monday
  19:30-21:00 #home", "todo pay rent on the 1st". What it was taken for shows below the line as you type.
  Or drag over the hours in the page.
- **Changing.** Drag an event to move it, or its lower edge to change its length. For a repeating
  one Tubcal asks whether you mean that day, the days from there on, or all of them. `z` undoes.
- **Tasks** can have a day or none. The column on the right has those still to do.
- **Reminders** ring only while Tubcal is open. Those you missed show at the next start if they're still of
  use.
- **Other places' time.** An event can be on another town's clock, and **Settings → Calendar** can put
  other places' hours beside yours.
- **Copy my free times**, in the menu with the three dots, puts the free hours of the days on the page on the
  clipboard, as text to send to somebody.
- **Import and export.** It reads calendar files (`.ics`), Google Calendar's export (`.zip`) and tables
  (`.csv`) from Google, Outlook or Notion. It saves one event, a calendar, or all of them.
- **Invitations.** With Mail installed, a mail with an invitation shows the time, what else you have then,
  and buttons to answer. To invite people, add their addresses to an event. Google, Outlook and many
  other servers send the invitations themselves; for the rest they go out from your account in Mail.

The name under the date is one of the 72 seasons of the old Japanese almanac, each some five days
long. **Settings → Keys** has the calendar's keys.

### On the phone

- Swipe to go to other days, and pull the hours apart with two fingers to make them taller. Tap the date
  at the top to choose a day.
- **+** takes the same lines as on the computer. Hold an empty hour to begin an event there.
- Hold an event to lift it. Move it, or pull its ends, and tap **Save**. Nothing changes before that. In the
  list, holding an event shows what you can do with it.
- The three dots have your calendars, import and export.
- Reminders are notifications, and come with Tubcal closed too. With Tubcal closed, it looks for changes
  every 15 minutes or so; Android decides when exactly.
- The Assistant answers from the calendars on the linked computer.

## Minigames

Chess is the first game here. You can play a friend in three ways:

- **With a code.** Tubcal makes a code of 16 letters and digits, you send it to
  your friend, and they type it in their Tubcal. Nobody needs an account. Moves
  are sent while you both have Tubcal open; otherwise the game waits until
  you're both back.
- **Through Chat**, in an encrypted conversation of two. The invitation is a message in it, and the
  moves are encrypted messages that don't show. You don't have to be online at the
  same time. Both of you need the Chat module.
- **On Lichess.** Link your account in the browser and challenge a friend by
  name. They can play in any browser or in Lichess's app. The games are casual
  and don't count for a rating.

The computer plays at eight levels, from very gentle to its best, and works
offline. There are 2,134 puzzles of one to three moves.

Finished games stay in the list. **Analyse the game** has the computer go
through the moves, and each gets a sign like the ones on chess.com: brilliant,
great, best, excellent, good, book, inaccuracy, mistake, missed chance or blunder.
Choose a move to see its sign on the board and the best move as a green arrow. If
there's something to say about it, a note beside the piece says it. A game can also be
copied as PGN.

Drag a piece, click it and then its square, or type the move (`e2e4`). The arrow
keys step through the moves. A right click marks a square in red, and dragging with
the right button draws an arrow. A left click on the board clears them. **Settings → Minigames** has
switches for coordinates, legal moves, sounds and the garden background.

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
  Linux), which needs no administrator rights, runs only while Tubcal is open, and is deleted
  when you remove the module.
- Whether you want to talk with it. The speech models are 180 to 620 MB.

A graphics card with 6 GB or more, or a Mac with Apple Silicon, answers in a second
or two. Without one, choose the small model.

**Talking.** Press Space and speak. It notices when you've finished, answers aloud
and listens again. Speak over it to stop it. The conversation ends when you press
Space or say nothing for 15 seconds, and the microphone is closed the rest of the time.
In **Settings → Assistant** you can turn on "Hey Tubcal", which starts a conversation from any
page. The microphone then stays open while Tubcal runs.

**Better English recognition.** **Settings → Assistant → Speech recognition** has a second model for
English, "More accurate". It gets more words and names right, especially in a noisy room.
It is a 482 MB download and takes about 1 GB of memory while you talk. The standard one is
used until it has arrived. The one you don't use stays on the computer until you press
"Delete unused" on the same page.

**What to ask.** Say "open", "show me" or "play" with a name or a page: "open Frieren",
"show me the anime of winter 2026", "open the mail settings", "play episode 3 of Cowboy
Bebop", "open the newest Veritasium video". It also looks things up that aren't on your
computer: AniList for anime ("romance from 2023", "who voices Spike Spiegel in English",
"like Mushishi"), your Stremio add-ons for films and series ("popular horror films", "series
from 2019", "films by Akira Kurosawa"), YouTube, Apple's podcast directory, and the
sites Read has. It can't change your anime list or scores.

With Calendar it answers "what's on tomorrow", "when am I free on friday" and "when is the dentist", and
takes "add lunch with Rui friday at 1", "move the dentist to thursday" or "delete the meeting". It
shows each change as a card and makes it only after your yes.

It controls what's playing ("pause", "jump to 0:38", "go back ten seconds", "minimize the
video", "close it") and reads your own lists aloud or in writing: the channels you follow,
your anime by shelf, the films and series you want to watch, your podcasts, what you watched. "The next episode
of One Piece" is the next one you haven't seen. "Open that story" or "open the second one"
means something it just told you about. A name that was heard wrong is compared with the
names in your own rooms, so "nine lana" finds 9Lana. If it still gets a name wrong, say
only the name again.

A video or episode pauses while you talk and resumes afterwards.

**What it may do.** It reads your modules, and opens, plays or saves something when
you ask. It sends an email or a chat message only after showing it to you and getting a
yes. After it has read your mail or chats, it also asks before it searches a site
on the web. **Settings → Assistant** has a switch for each module. One that is turned off
or not installed isn't mentioned to the model at all.

A local model makes mistakes, small ones more often. Check what matters in the
source under the answer.

Speech recognition in Japanese, Korean, Arabic and Vietnamese is powered by Moonshine AI,
whose licence covers personal use; a business has to register with them.

## Films & Series

Everything in the room comes from [Stremio](https://www.stremio.com) add-ons, the
[Internet Archive](https://archive.org) and your own files. You don't need Stremio or an
account with them.

- **Home** has what you're in the middle of, your list and what's popular.
- **Discover** goes through your add-ons' catalogues, by kind and genre.
- **Library** has the titles on your list, watched, rated, favourite or in your folders.
- **Calendar** has the coming episodes and films of the titles in your library.
- **Add-ons** is where you add them, switch them on and off, and remove them.

A title's page lists its streams by add-on. **Play** starts the best direct one within
your quality setting, and goes on from where you stopped. When an episode ends the next one
starts after eight seconds, with the same kind of stream. You can turn that off in
**Settings → Films & Series**. Only stream what you have permission to watch.

### In the player

The column on the right has four tabs for a series and three for a film:

- **Episodes**, by season.
- **Streams**, by add-on. Choosing another one keeps your place.
- **Subtitles**, by where they come from: the video itself, or an add-on. You can shift
  their timing, or load an SRT, VTT, ASS or SSA file of up to 8 MiB.
- **About**.

Subtitles in your language come first, and among those the ones made for the release
you're playing. Subtitles marked as machine-made aren't offered. **Settings → Subtitles**
sets the language and how they look.

### Add-ons

Four of Stremio's own come with Tubcal, and you can switch each off:

| Add-on | What it has |
| --- | --- |
| Cinemeta | Catalogues, and what a title is |
| OpenSubtitles | Subtitles |
| WatchHub | Links to the services that have a title |
| Public Domain Movies | Old films, all of them P2P |

To add another, paste its `https://` or `stremio://` link, or pick one from the list
under **From Stremio's list**. The manifest link, the add-on's own page and its
`/configure` page all work. An add-on that needs an account is set up on its own page,
which gives you the link to paste.

An add-on's link can hold a sign-in, so Tubcal shows only its name and host, and doesn't
send it to a linked phone. The links are in plain text in `films.json`. To keep one
out of that file, set `TUBCAL_STREMIO_ADDON_URL` in the environment; it's then used in
place of the ones you added.

Tubcal plays public HTTPS video, HLS and torrent info hashes. It leaves out
streams that need headers of their own, archives, and add-ons for adults.

### P2P

Many add-ons list only torrents. Those need the **P2P streams** module and the **P2P
streams** switch in **Settings → Films & Series**. While one plays, everyone sharing
it can see your IP address. Tubcal starts one only if you choose it, or go on with a
title you already chose one for.

- Tubcal finds others through the public DHT, ignores the trackers a stream names, and
  doesn't upload.
- It needs room for the video and 128 MiB more on the disk that has Tubcal's cache folder.
  A 4K film can be 80 GB. The file is temporary and goes when you close the player or
  play something else.
- Private torrents don't play.

### Free films and your files

Tubcal looks for a film in the Internet Archive when Wikidata says it's in the public
domain or under a Creative Commons licence, or it came out 96 or more years ago. The
Archive's copy has to be marked as free too.

Files in the folders you add in **Settings → Films & Series** are matched by name, such as
`Detour (1945).mkv` or `Twin Peaks S01E02.mkv`.

### What others can see

- Your add-ons get what you search for and the IMDb number of what you open. Subtitles
  and streams come from hosts they name, which see your IP address, in a private session
  too.
- Tubcal fetches only from public addresses, and checks the addresses inside HLS
  playlists as well.

## Where Read gets its manga

Read finds titles on [AniList](https://anilist.co), and that's where a title's page has its
description, authors, dates, characters and related titles from. No account is needed. With one linked,
Read shows your list and updates your progress as you read.

AniList has no chapters. When you open a title, Read looks for it in the sources you added, and tells you
if none has it. If several do, it takes the one that matches best and has the most chapters. A
menu on the title's page has the others, and Read remembers what you pick for that title. If a source
has it under another name, you can search under that name.

You add sources in **Read → Sources**:

- **Lists of sources** are made by other people, in the Aidoku format. You type a list's address and
  install the sources you want from it. Tubcal comes with no list, and doesn't suggest or check any.
  Sources run in a sandbox (WebAssembly) without access to your files.
- **Your own files**: on the computer, a folder with a folder for each title (CBZ, ZIP, EPUB or
  folders of pictures in it). On the phone you pick files, and Tubcal copies them.

You can download chapters to read without a connection. Removing a source also deletes its downloads.
The computer and the phone each have their own sources and downloads. A linked phone shares your desk and
your place in each title, but not those.

The part that runs the sources is a cut-down copy of
[Sumidoku](https://github.com/Sumidoku/Sumidoku), a manga server. It runs inside Tubcal and doesn't
listen on the network, so it has no address and no password.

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
  ignores user configuration and plugins. The News and Wikimedia clients
  also check the public addresses they connect to over HTTPS. If you have
  configured a proxy for these clients, the proxy resolves destinations.
  News can read a local feed you add.
- A search in Read goes to AniList. When you open a title, its names go to every source you added
  and switched on. Sources connect to their own sites, which see your IP address, and can also reach
  addresses on your own network. What you read, your downloads and the sign-ins you give sources
  are in folders only your account can open; they aren't encrypted there. In a private session
  your place isn't recorded, but titles you look at stay in the sources' database.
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
  leaves the message out of notifications. A file you open goes to a private temporary
  folder until Tubcal closes.
- A call goes through the LiveKit server your Matrix server names, and through the ones the
  others in it use. These see your network address, who is in the call and when, and
  how much is sent. In an encrypted conversation they can't hear or see the call itself. The camera and
  the microphone are only opened in a call, and the camera only once you turn it on.
- What you share from the Anime goes into the conversation as a message, and its picture comes from AniList. In a
  watch party the computers tell each other, encrypted and through your Matrix servers, which episode is on and where
  you are in it. The servers can't read that, but they see that you and the others keep sending each other something.
- Calendar talks to the servers of the calendars you connect and to nobody else. Google, Microsoft and
  Notion open their own sign-in page in your browser. Notion's sign-in lets a program reach all your account
  can; Tubcal only asks for calendars. Passwords and sign-ins are in the desktop's keyring or
  Windows' Credential Manager, or without either in a file that only your account can read. The calendars
  are in `calendar/` in Tubcal's folder, which only your account can open; they aren't encrypted there.
  A linked phone and computer send each other the calendars that don't come from an account, encrypted.
  Inviting somebody or answering an invitation sends them a mail.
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
  you sends that site the words. Sound from the microphone is not saved. Conversations are
  kept in your profile until you delete them; the last 400 stay. A private session
  keeps none. If you point `OLLAMA_HOST` at another computer, Tubcal ignores it.
- You link a phone and a computer with a code that works once, for ten minutes. They use it to
  exchange permanent keys, and from then on the computer answers only linked phones. While a phone is linked or a code is shown, the computer listens for connections and
  stays connected to one of iroh's relays, which sees its IP address. An unlinked phone can't
  connect. Nothing syncs while either side is in a private session.
- On the phone, a sign-in to Mail, Chat, Calendar, AniList or Lichess is encrypted with a key that Android's keystore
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

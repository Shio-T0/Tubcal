# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Current desktop architecture

The desktop app is the Cargo workspace in `desktop/`. Use the
[README](README.md) for builds, tests, privacy, the database layout and what each
crate is ("How it's put together"). Release packaging lives in
`desktop/bundle.py` and `.github/workflows/desktop.yml`.

**Changelog:** `CHANGELOG.md` has a section for each version since 1.21.0, `## <version> (date)`,
the newest first. A change a user would notice gets a line there in the same commit, under the
next version (`## <version> (not released)` until its date is known): what they can do now or what
no longer goes wrong, in plain words and without names from the code. `desktop/changes.sh <version>` prints a section, the
workflow puts it in the GitHub release, and `desktop/release.sh` refuses a version without one.

Every room is a module: a Rust `dylib` the core opens with libloading. An installer
has only the core. The first window (`core/ui/chooser.slint`) lists the modules and
downloads what's ticked from the same GitHub release, checked against
`modules.json` beside the program. **A computer never has a module's code, tools or
data that weren't asked for**, so keep these:
- The core names modules only in `core/src/catalogue.rs`. A module depends on the
  core and never on another module; they reach each other through
  `core/src/shell.rs` (the `Module` trait, `shell::all()`), `core/src/player.rs` and
  the globals in `core/ui/data.slint`. Something only one room uses goes in it.
- Whatever a module keeps (files, tables, `desktop.json` keys) is listed in its
  `Kept` in the catalogue, or "Delete what it kept" leaves it behind.
- `libmpv`, `yt-dlp` with Node, `player` and `anilist` are parts, on disk only while
  an installed room uses them.
- Always build the whole workspace. `cargo build -p` resolves features differently,
  which gives another core, and modules built with the first don't open.
- A C library linked into the core (SQLite, aws-lc) is reached from modules only
  through the symbols `core/build.rs` exports. A new `sqlite3_*` call from a module
  may need its name in `SQLITE` there, or that module fails on Windows.
- In a module's Slint, a global has to be used by its `.slint` for `ui().global()`
  to have it; otherwise take it from `tubcal_core::ui()`. Page children need
  `x: 0px` or the page's layout loops.
- `desktop/vendor/i-slint-compiler` is Slint's compiler with a small patch
  (`vendor/README.md`); redo it when Slint is upgraded.
  `desktop/vendor/iroh` is iroh with one line changed: a constant can't hold the address
  of something in another DLL, so such a module links on Linux and not on Windows.
  `cargo xwin build` (below) shows it.
- Checks: `bundle.py stage` then `bundle.py check` starts the staged program with
  different modules and compares what's on disk; `linux/smoke.sh APPIMAGE PARTS`
  and `linux/distros.sh` do it with the AppImage. `TUBCAL_MODULES_FROM=<folder>`
  takes modules from a folder instead of GitHub.
- The sidebar's groups are `core/src/sidebar.rs`: `desktop.json` `sidebar` holds
  each group's name ("" is only a line), whether it's folded, and its rooms in
  order, rooms not on this computer included, so one that comes back keeps its
  place. Nothing is kept until you change something, so the defaults can change.
  The rules are pure and tested. The host works out every row's `y` (`lay`), so a
  row glides when it moves; a drag asks `held_at` on every move, and Saved is a
  row like the rooms. Settings → Appearance arranges it by the keys. Its global
  is `Arrangement`: Videos has a `Side` of its own, and a core global can't share
  a name with a module's.
- The sidebar's edge is drawn with the pointer: `sidebar::drawn_to` has the rules, `AppState.side`
  the width as it's shown (a page always keeps 648px). Past its narrowest `Arrangement.narrow` is
  on: only icons, no names, folds or room's own list (`side_width`, `side_icons` in `desktop.json`).
- Grey letters get clearer with `Theme.clear` (Settings → Appearance, `clear_text`): each goes from the
  contrast it has to the most it needs. Take greys from `Theme.ink-2` to `ink-4` and `ink-off` (what can't
  be pressed); a room with greys of its own gives them through `Theme.cleared(…)`, or the slider misses them.
- Words in the interface are few and plain. A `hint` is only for what's so now, a warning
  or something you have to do; an explanation goes in `about`, which `Row`, `Wide`, `Step`,
  `Group`, `Head` and `SectionHead` show behind an `Info` icon (`core/ui/widgets.slint`).
  What could leak or be lost stays in sight, never only behind the icon.
- A field of one line is a `LineInput` (`core/ui/widgets.slint`, from `@TcCore`),
  never a bare `TextInput`: that one neither clips nor follows the cursor, so long
  words ran over what's beside it or out of sight. It has no size of its own: give
  it `width` and `height`. Its `color` is the words'.

### Chat (`desktop/modules/chat/`)

A Matrix client on matrix-rust-sdk. `src/matrix/` talks to the SDK on a tokio runtime
of its own and knows nothing of the window; `src/chat/` is the room, all on the UI
thread. `engine::ask(future, done)` crosses over and back, `engine::tell(Event)`
brings news to `chat::on_event`.
- Everything on disk is encrypted: `vault.rs` (`state/chat/vault.json`) holds the
  sign-ins and each store's key, opened by the keyring, else a 0600 file, or a
  passphrase. Media stays in the SDK's encrypted store; a file you open waits in
  `$XDG_RUNTIME_DIR/tubcal-chat` and is cleared at the next start.
- One Tubcal at a time has the chats: `vault::alone` holds a file lock on
  `state/chat/in-use`, and a second copy shows `Unopened`. The SDK is told so
  (`CrossProcessLockConfig::SingleProcess`); its default writes to disk for every
  message it reads, which made opening a chat slow.
- The SDK stops a room's queue after a network error: `account::keep_sending` starts
  it again. Answers in a check made inside a room wait for the encryption sync:
  `verify::nudge` wakes it.
- Everything a person or server wrote goes through `text.rs` (words) or `rooms::clean`
  (names) before it's shown, and a link whose words name another host asks first.
- Never hold a `RefCell` borrow in the head of a `match` whose arms borrow again: it
  compiles, and panics (it did, on sending a voice message).
- Try it with two debug copies against a local Synapse container
  (`TUBCAL_DRIVE=<file>`: `chat open|say|line|proof|seek|space …`), never a real
  account. A copy that records needs a virtual microphone with PipeWire's fallback
  off, or it records the real one.
- `core/src/fonts.rs` puts the colour emoji font among the fallbacks, behind a font
  that has letters. It also gives Slint a copy of the monospace font at another scale
  ("Tubcal Code"): Slint draws `code` at 85% of the text's size, which is too small in
  many fonts. For a block of code use `Prefs.code-font` at 0.85 of the words' size.
- `core/src/desk.rs` has notices, opening files and what counts as
  a file that can run code; Mail uses it too. `shell::sounds(who)` keeps one sound at
  a time between rooms. macOS needs `desktop/macos/Info.plist` for the microphone.

### Calls (`desktop/modules/calls/`, and `matrix/calls/` in Chat)

Voice, camera and screens in a Matrix conversation, over MatrixRTC and the server's LiveKit. It's
in two halves that meet in `core/src/calls.rs`: **Chat has the Matrix half** (who's in, the keys, the
pass for the media server, ringing), **Calls has the media half** (LiveKit with WebRTC, the microphone, the
camera, the screen, the pages). Chat works without Calls, shows who's calling and offers the module.
- `matrix/calls/`: `wire.rs` is everything that's written to others, pure and tested, as Element Call
  writes it (its code and lk-jwt-service's are AGPL: read them, copy nothing). `keys.rs` says when there's a
  new key and who gets it, `passes.rs` asks for the way in, `session.rs` is one call, an actor on Chat's
  runtime. Membership is a room state event (`org.matrix.msc3401.call.member`); the Matrix 2.0 form with
  sticky events isn't read, nor are the old calls (`m.call.invite`), which only leave a line.
- **One server, one connection of yours.** LiveKit throws out the first when the same name comes in
  again, and the two then do it to each other for ever. Your own way is made before the others are looked at, and
  `one_way` joins two that turn out to go to the same address.
- Nothing goes out before it's sealed: `seats` before `key`, tracks are published muted and opened once
  the key is in (`engine.rs`). `Rules.strict` (Settings → Chat) keeps the key from devices nobody confirmed; the
  tile says so.
- An address somebody else wrote in a room is only spoken to when it's on the open internet (`passes::fit`).
- A group made elsewhere may let only its moderators into calls: `wires::shut` and "Allow them".
- WebRTC is Google's, prebuilt by LiveKit and linked in whole: `bundle.py webrtc <folder>` gets the pinned one,
  `LK_CUSTOM_WEBRTC` tells the build. Without it webrtc-sys downloads the same one, unpinned. It wants clang++ and glib's headers on
  Linux, the static C runtime on Windows (`.cargo/config.toml`, never a shell: Git's bash turns `/MT` into a path), `-ObjC` on macOS (`build.rs`). `screen.rs`'s `xtest` has two empty
  functions it asks for and never calls; `ldd -r` on the library must list nothing undefined.
- Wayland shares through the desktop's portal, X11, Windows and macOS through WebRTC's own list.
- `ring.slint` and `bell.rs` are the wind chime; `bell.rs` makes its sound, there's no file. The paintings are in
  `modules/calls/ui/art`.
- Try it: `TUBCAL_DRIVE` takes `chat call [video|answer|decline|hush|state|pose]` and
  `calls go|mic|camera|screen|share <n>|devices|small|large|pin <n>|leave|state`. `TUBCAL_CAMERA=drawn` is a camera that's drawn: use it
  always, or the real one films. Sound only on a PipeWire of its own, as for the Assistant. It needs Synapse with
  `msc4143_enabled`, `max_event_delay_duration` and `matrix_rtc.transports`, a LiveKit server and
  lk-jwt-service, all in containers. A call with Element Call in a headless browser (`--use-fake-device-for-media-stream`) is
  the check that matters after a change to `wire.rs`, `keys.rs` or the engine's keys; its device isn't confirmed, so `strict`
  has to be off.

### Anime in Chat (`desktop/modules/anime/src/anime/{cards,give}.rs`, `anime/party/`)

Sharing from the Anime in a conversation, and watching together. The user's choices: the computer first (the phone shows
the words and the link); everyone waits for whoever loads; playing something else steps out of the party; a Party tab.
- The two modules meet in `core/src/post.rs`: Chat is the `Carrier`, the Anime a `Reader` (a card under a message, its
  presses) and the giver behind the television beside Chat's writing line. Live control is a `Whisper`, an encrypted to-device message
  (`matrix/whisper.rs`), and the player asks its `Leader` (`core/src/player.rs`) before it does anything.
- **A share** is a message anybody can read, with the letter inside it marked `"told": true`. Only then does it stand in the
  conversation, wait like a message when it can't go out, and ring. What's written in it is a stranger's: `cards::read` takes an id, clean
  words and a picture from `s4.anilist.co`, nothing else.
- **The rules of a party** are `party/together.rs` (`clock.rs`: how far two clocks are apart), pure. `together_tests.rs` has people with
  clocks, players and networks of their own: put a case there before you change a rule. `party/mod.rs` is the glue: the player
  (`Lead`), the letters, the `Party` global.
- At an episode's end the player puts its place and length back to nothing before it says it's over; `Together.long` is for that.
- What the party does to the player itself goes through `own(…)`, or the player asks the party about it again.
- One party at a time, in encrypted conversations only. Who's in it comes from hidden `in` and `out` letters, so a card knows it without
  a party. `watch_party` in `desktop.json` is one that a crash left: `minute()` says `out` for it.
- The player's theatre covers the sheets of Chat and the Anime: `party::ask` makes the player small first.
- Try it: three debug copies against a local Synapse, with a stand-in for AniList (`TUBCAL_ANILIST_AT`) and for the episodes
  (`TUBCAL_EPISODES_AT=http://127.0.0.1:<port>` plays `<mal id>/<episode>/<sub|dub>/master.m3u8` from there). `TUBCAL_DRIVE`:
  `party ask <id> [ep]|leave|back|on|tab|say|state`, `give view|type|choose|note|turn|share|watch|state`,
  `chat card [title | button]|pick to|note|turn|send`. In `party state`, equal `spot`s are players in step (some 50 ms apart is usual).

### Calendar (`desktop/modules/calendar/`, and `android/rooms/calendar/`)

Every calendar in one place: Google, CalDAV (iCloud, Fastmail, Nextcloud…), Outlook, Notion, addresses that are
only read, and calendars without an account. The user's choices: the look of an old Japanese almanac; the Google registration is
each person's own, with room for a shared one in the build (`TUBCAL_GOOGLE_CLIENT_ID/_SECRET`);
**no dates from the other rooms**. The first lines of each file say what it does. What isn't obvious:
- **An event is its iCalendar text.** `event.rs`'s `Item` is a tree (`ics.rs`) with what Tubcal understood of it beside;
  `Event::write` changes only what's different, so what Tubcal doesn't know goes back to the server as it came.
  Google's, Graph's and Notion's events are turned into the same text.
- **A key** is `"<row>|<occurrence>"` (`deeds::split`). Every change goes through `deeds.rs`, which gives an `Undo`; then
  `post::changed` (letters to guests) and `room::did` (the note with Undo), in that order. `room::rewrite` asks guests again when
  the time has changed.
- Yours is written here first and goes out later (`work.rs`, a thread an account); `merge.rs` lays your change over theirs.
- `store::with` borrows for as long as its closure runs: never call it, or something that does (`room::found`,
  `room::clash_words`), inside another. It compiles, and panics.
- What's typed or said: `said.rs` (spoken hours to digits) → `quick.rs` (a new event out of a line) and `spans.rs` (a
  stretch of time, or where something's to go). Pure; add the wording that went wrong as a test.
- **The Assistant**: `knows.rs` answers, `errands.rs` makes a `Plan` (`core/src/ask/plan.rs`) that is shown and only kept after a
  yes. The model is only trusted with what's meant: days, hours, repeats and which event are worked out in Rust from the
  user's own words.
- **Invitations**: `core/src/agenda.rs` is between Mail and Calendar (`Keeper`, `Sender`). A letter waits 9 seconds, so Undo
  catches it. Servers that tell the guests themselves (`Account.sends`) get no letters from here. A guest's first answer is
  noted when its mail is opened; one that contradicts it is asked about.
- **Somebody else's event never goes to a server with its people in it** (nor one out of a file): Outlook and Notion make
  whoever puts it in the one who asks, and write to everybody. They get it without guests and under another UID;
  the people and the real UID stay here (`Item::quiet`, `copied`, `X-TUBCAL-ID-COPY`, `store::with_people`), `by_uid`
  finds it by the real one, and answers go by mail. Google takes it by `events/import`, CalDAV with
  `SCHEDULE-AGENT=NONE`. `somebody_elses` in `sync/live.rs` counts who'd have got a mail.
- A calendar without an account is known by a lasting name (`Cal.remote`), and a linked phone and computer keep those
  the same (`share.rs`); never an account's or a subscription's.
- `core/src/season.rs` has the 72 seasons, News' calendar too. The month's pictures are `ui/art` (ink and red apart, so
  both themes colour them).
- Tests: `tubcal_calendar`'s binary; `rule_cases.txt` is what python-dateutil makes of some rules (`rule_cases.py`). The
  live ones in `sync/live.rs` need Radicale or Nextcloud in a container, and `sync/stand_in.py` for Google, Outlook
  and Notion. Never a real account.
- Try it: `TUBCAL_DRIVE` takes `calendar view|on|add|enter|find|open|edit|new|task|about|import|export|undo|ring|state …`
  (`room::drive`). `TUBCAL_GOOGLE_AT` and the like in `oauth.rs` point a debug build at the stand-in. Mail from a GreenMail container.

The phone's room is `room.rs`, `edit.rs` and the rest themselves (`native/calendar`), over the stand-in for Slint:
- `native/faces.rs` (Minigames has it too) reads `ui/data.slint` and writes the properties and callbacks out for Kotlin:
  `Desk`, `Draft` and `Set` in `Calendar.kt` go by the same names. A new property is there after a build; a list's
  fields need a line in Kotlin's class.
- The pages with days aren't the desktop's: `native/calendar/src/pages.rs` says what's on one, `Leaves.kt` asks for it
  and the one beside it, `Hours.kt`, `Month.kt` and `Days.kt` draw it. `Where` is the day you're on; Rust hears of it (`at`),
  and says so when it goes somewhere itself (`on`).
- Moving something is held, drawn, then **Save** (`Moving` in `Hours.kt`); nothing is kept by a drag alone.
- **Reminders** are Android's: Rust says what rings in the coming weeks (`native/calendar/src/bells.rs`), `Bells.kt` keeps it and
  sets one alarm, so they come with Tubcal closed and after a restart. `work::rest` stops the sync threads while Tubcal is closed;
  `Background` has one round every 15 minutes.
- Invitations in Mail on the phone: `Letters` and `Dates` in `core/Module.kt` are what `agenda.rs` is on the computer, with
  `agenda::Card` as the shape, and Mail's `invites.rs` for both. `Line.same` says whether own calendars are on the linked
  computer too.
- The Assistant on the phone answers from the linked computer's calendar; `knows.rs` and `errands.rs` aren't in the phone's library.
- Try it: `e.sh start --es ask "'calendar|drive|{\"words\":\"add …\"}'"` asks a debug build's Rust directly, the answer is in the log;
  `stand ins` with `{"TUBCAL_GOOGLE_AT": …}` points it at `stand_in.py` from the next start on (`adb reverse` for the port).

### Minigames (`desktop/modules/games/`)

Chess for now. `src/chess/` is the game, `src/friends/` the three ways to play
somebody, `src/room.rs` the pages (`games`, `chess`, `chess:<id>`, `chess-puzzles`)
and `src/garden.rs` + `garden.frag` the raked sand, a shader painted into a texture.
Another game gets a folder beside `chess/`.
- `chess/keep.rs` holds every game (`state/games/chess.json`, 0600) in a `RefCell`: a
  closure given to `keep::edit` or `keep::change` must never call `keep::…` again
  (it compiles, and panics). Work out names and such before it.
- `chess/letter.rs` is what two Tubcals say to each other, the same by code and by
  Chat: a letter holds the whole game, so a lost one costs nothing, and every one
  is checked against the rules (`letter::invited`, `receive`). Old and strange ones
  are ignored.
- By code (`friends/code.rs`): iroh, a lasting key in `state/games/key`, the endpoint
  only open while a game needs it. Through Chat (`friends/chat.rs`): the games never
  know the Chat module. `core/src/post.rs` is between them: Chat is the `Carrier`, a
  `Reader` gets the letters. Chat's `matrix/letters.rs` sends them as hidden events
  (`io.github.shio_t0.tubcal.letter`) and takes only encrypted ones, in
  conversations of two. A letter the server refuses is taken out of the
  SDK's queue, which it would block, and written again later (`tie.lost`).
- Lichess (`friends/lichess.rs`): the Board API, friends' casual games only. The server's
  moves count; one it refuses is taken back here.
- The computer (`chess/engine.rs`) searches on a thread of its own; look-back
  (`chess/look.rs`) uses it too. `ui/pieces/draw.py` draws the pieces.
- What a look back says: `chess/verdict.rs` gives every move its sign (`Kind`; the
  same numbers in `ui/signs.slint`'s `Verdicts`; `ui/signs/draw.py` draws them) by the
  share of the point it gives away, with chess.com's steps, and words only where there's
  something to say. The game keeps `worth`, `better` and `next`, and the signs are worked
  out from those each time, so a change in the judging reaches games looked at before.
  `table::remark` shows the sign, the green arrow and the note once the piece has landed;
  `scribble::perch` finds the note a place. A debug build searches less deep, so its signs
  differ from a release's: judge the judging in release.
- `Sit.pen` is what the right button drew; `draw()` drops it when another position is shown.
- aws-lc functions called from this module (iroh's and reqwest's TLS) have to be in
  `AWS_LC` in `core/build.rs`, or it doesn't open on Windows. `nm -D --undefined-only`
  on the Linux library lists them.
- Try it: `TUBCAL_DRIVE` takes `games begin|play|puzzle|invite|choose|press|say|keep …`
  (`room::drive`); `rclick x y` and `rdrag x y x y` are the right button. Two debug copies can play by code; Chat needs the local Synapse;
  for Lichess, `TUBCAL_LICHESS_AT=http://127.0.0.1:<port>` points a debug build at a
  stand-in. Never the real lichess.org.

### Assistant (`desktop/modules/assistant/`)

A local AI over Ollama that looks things up in the other rooms, by writing or aloud.
- **The rooms** meet it through `core/src/ask.rs`: `Module::knows()` gives a `Source`
  (`find`, `latest`, `read`, `open`, `play`, `look_up` on the web, `writer`), one `knows.rs` a
  room. The module never names a room: `ask::sources()` is what's installed, so a room
  that isn't there or is switched off (`Prefs.off`) isn't in the prompt, the tools' enums or
  an answer. A new room with something to find gets a `knows.rs`. `ask::terms/fit/around`
  are the words, the score and the excerpt. A source answers from what's on the computer;
  only `look_up` and `by_name` ask a site.
- **What it says has to be so**, and a small model is careless, so the code does the work:
  - Names, pages and wishes are understood in Rust. `ask::called(title, name)` says how surely
    something is called that (4 the same, under 1.4 it isn't), `ask/wish.rs` takes a wish apart
    ("romance of 2023", "films by X from the fifties"; `only_names` is "Tokyo Story cast" →
    "Tokyo Story"), and each room's `plan()` in `knows.rs` (the Anime's in `wanted.rs`) says what
    is asked of its site. What couldn't be asked for is told in the answer's text.
  - `Source::pages()` are the pages it can open; `Page::of_time()` is one that takes a year and
    nothing else. `Source::facts()` are the words of questions its site answers.
  - A tool's result says what happened, in words that can't be taken for something else: "On the
    screen now: …", "NOT found, and nothing was opened". Dates are whole and with the year
    (`fmt::day_ahead`), counts are counted, and who made something is always in a list: what's
    left out, a model fills in from memory.
  - `Desk::glance` has the call ready for "open …" and for facts, when the model answers without
    a look; `with_page` opens the page itself for "show me …"; `elsewhere` goes on to the other
    rooms when the one the model chose has nothing.
- **Plain sentences don't wait for the model.** `src/meant.rs` reads "open up …", "play my next
  episode of …", "pause", "jump to one minute twenty", "that story about …", "the second one"
  (pure, with the user's own phrasings as tests); `Desk::sure` makes a call of it and
  `Question.first` runs it before the model says a word. `Question.hint` (from `glance`) is
  used only when the model starts answering without a tool. What isn't plain stays the model's.
- `src/honest.rs` holds an answer against the tools that ran ("I've opened it" with nothing
  opened, "I can't pause"): the answer is dropped and asked for once more, and said again it
  becomes `SORRY`. `Question.own` is the look taken for the model when it won't look itself at
  something of the user's.
- What was heard wrong: `core/src/ask/sound.rs` compares by sound with `Source::names()`, the
  names in every room (`with_names`, kept two minutes). A long name of one word may end
  another way ("Veritasian"), and one with another number in it is never meant. It never puts a person's name right by
  itself. `Source::lists()/list()` are the user's own lists (tool `list`), `Source::also()` what
  a room is called besides, `Module::playing()/control()` the player's side of the tool `player`.
- Talking pauses what plays (`HUSHED` in `room.rs`), and `unhush` lets it go on after, unless it
  was told to pause. Something that starts to sound ends the conversation aloud.
- An anime's NEXT EPISODE is the first one the user hasn't seen, not the next to air.
- `src/tools.rs` is what the model can do. Text from a mail or a page is data: nothing is sent
  (`write`) without a yes on the screen or aloud, and once a private room was read
  (`Talk.private`) a web search waits for one too. Keep it so when you add a tool.
- `src/mind/`: `host.rs` is Ollama's HTTP API, only on this computer; `own.rs` a private Ollama in
  the cache folder, a child that ends with Tubcal however it ends; `models.rs` the ones on
  offer; `talk.rs` the rounds of asking and looking. `Question.hint` is what a room has on
  a question before the model asks: an answer that starts without a look is dropped for it.
- `src/voice.rs` has the turn-taking on a thread of its own, `sound.rs` the microphone, the
  loudspeaker and the echo canceller, `speech/` sherpa-onnx through its C API (`sys.rs` holds the
  structs of version 2.0.4: check them again when `SHERPA_VERSION` in `bundle.py` goes up).
  Only models pinned by SHA-256 are opened: one it can't read ends the process.
- What hears a language is `Lang::ear(fine)`: English has a larger model too (`Prefs.fine`,
  Settings → Hearing, `prefs::hear_with`), and `speech::needs/ready/unused/tidy` go by the same
  choice. It's chosen once it's here; the other stays until "Delete what isn't used". Try it with
  `assistant hearing fine|plain|stop`.
- `src/ring.rs` + `ring.frag` is the ring, a shader into a texture (`player::Painter`). Slint
  takes such a texture as straight alpha.
- The library comes with the `speech` part. For a build from the repository:
  `bundle.py speech desktop/target/speech`.
- Try it: `TUBCAL_DRIVE` takes `assistant ask|say|press|end|yes|no|fresh|setup|mind|begin|put wake on|pose speak …`
  (`room::drive`), and prints what the model asks for; `assistant ink` reads `ring.frag` again.
  Mail from a GreenMail container, a feed from a local server. Aloud only on a PipeWire of its own
  (`XDG_RUNTIME_DIR` of its own, null sinks, a loopback as the microphone, WirePlumber with the hardware
  switched off), or it records the real microphone. `OLLAMA_HOST=127.0.0.1:9` is a computer
  without Ollama. `assistant where` prints the page that's shown; `TUBCAL_ANILIST_AT=http://127.0.0.1:<port>`
  points a debug build at a stand-in for AniList. After a change to a prompt, a tool or a `knows.rs`, ask it
  some thirty questions, each more than once: one right answer proves little. `assistant say <words>`
  goes the way of something heard (names put right, `Desk.aloud`), `assistant playing` prints
  what the player does. Never pull or delete models in the user's own Ollama.

The notes below predate the Rust backend and the modules. References to the Python
server, web client, the older Android app, terminal client, and modular installer are
historical. Their sources and build steps have been retired. In the notes on the
desktop rooms, `desktop/src/<room>/` is now `desktop/modules/<room>/src/<room>/`, its
pages are in `desktop/modules/<room>/ui/`, `news/blocks.rs` and `news/net.rs` are
`core/src/blocks.rs` and `core/src/web.rs`, and tests run with
`cargo test --workspace` from `desktop/`.

### Phone and the link (`desktop/link/`, `desktop/modules/phone/`)

- `desktop/link` (crate `tubcal-link`) is the encrypted line between a phone and this
  computer, over iroh. Linking: a code of 16 signs (typed, or as a QR), both prove they know
  it, lasting keys are exchanged. **The phone calls, the computer only listens**, and only
  while a phone is linked. `wire.rs`'s `Proof` closes a line that has gone silent.
- `journal.rs` keeps two lists in step: the last change wins, and a list of five or more that's
  suddenly empty is taken for a lost file (not for `.places` and `.read`). A room says what's
  kept in step in `Module::shares()` (`core/src/share.rs`); never a Mail or Chat sign-in.
- `modules/phone/src/line.rs` answers: `hello`, `sync`, `watch`, `leave`, `lend` (the AniList
  sign-in), `bridge` (a tunnel to Proton Mail Bridge, those two ports only) and `assistant`,
  which `modules/assistant/src/far.rs` takes. What the Assistant opens or plays then happens on the
  phone (`tools.rs`' `Hands`, `voice.rs`' `Afar`); `ask::Source::afar` is a room's item for it.
- Tests: `cargo test -p tubcal-link`. `TUBCAL_DRIVE`: `phone link|done|say|put …|unlink`.

## The Android app (`android/`)

Kotlin and Jetpack Compose over the desktop's own Rust, with the same modules. One version
(`desktop/Cargo.toml`) and one release for all.

- **Nothing of the desktop's is copied.** `native/<room>` is a crate of the desktop's
  workspace (`phone-<room>`) that takes the room's files without a window by `#[path]`; `native/core`
  stands in for `tubcal-core`. So a UI-free function goes in a UI-free file (`gather.rs`,
  `share.rs`), and `cfg(phone)` (each crate's `build.rs`) is for what differs. After a change to such
  a file build both. Videos has no Rust: NewPipeExtractor, with ExoPlayer for every room.
- `native/slint` is a stand-in for Slint's types, so that Minigames' table and Calendar's room are used as they are.
- **The bridge:** `Lib.ask("what", …)` in Kotlin is `call()` in the crate's `lib.rs`;
  `bridge::tell` sends an event back. Each library has its own statics and its own folder
  (`files/rooms/<id>`). Never open one SQLite file from two libraries.
- `native/core/src/threads.rs`: Rust takes a pthread key per `thread_local!` and Android has some 130 for
  a whole process. The linker's `--wrap` in `native/build.sh` gives each library one.
- **Modules:** `rooms/<id>` and the shared `parts/{player,anilist}` are split APKs, listed in
  `core/Catalogue.kt`. The app finds `tubcal.<id>.<Id>` by name (`core/Module.kt`), and a room reaches
  another only through `Modules`. Two modules can't pack the same library: it goes in `app`, in the newest
  version any module asks for (`tools/try/deps.sh` lists what differs), or a release doesn't build. A room's
  manifest can only name strings of `app`'s; permissions are declared in `app`.
- `core/Nav.kt`: each room has a stack of pages, named by routes as on the desktop. A notice or a link
  opens its page in its own room.
- `core/Releases.kt` + `Installer`: `tubcal-android.json` in the release lists the APKs with their sums.
  Android 12 and later puts a new version in while Tubcal is closed; `Replaced` starts what waits.
- `core/Waiter.kt` is the one standing notice (mail and messages straight away, a friend with a
  code). `Background` looks in the rooms every 15 minutes and for a version every 6 hours.
- Chat: the unread count needs the SDK's automatic back pagination (`account.rs`); ignoring
  somebody empties every timeline, so `talk.rs` fills an open one again.
- Mail on Proton goes through the link to Bridge; when the way isn't open, `native/computer`
  answers with the reason as a mail server would, and `Module.reached()` tries again.
- What a press starts must not run in a `rememberCoroutineScope()` of something that press takes away (a closing
  sheet, a warning that clears): it's cancelled halfway. Use the page's (`entry.keep`) or `Core.scope`.
- The player's `Light.kt` is the brightness: the phone's own (`WRITE_SETTINGS`), by its slider's percentage. A window's
  `screenBrightness` locks the phone's slider and counts light, not what the slider shows (its middle is 1/12): it's only for
  when that isn't allowed, and is let go of (`free`) when you leave full screen or open the shade.
- `app/keep.pro` and `rooms/videos/keep.pro` are what R8 may not take out of a release.
- Words follow the desktop's rule: `Setting` and `Switch` (`ui/Fields.kt`) take what's so now as their
  second argument and an explanation as `about`, behind an info icon; `Choose` shows its `about` in its
  sheet. What could leak or be lost stays in sight. Say it the way the desktop does (Remove, Install, Check,
  Notifications, Download, Search, Sync), "tap" for "press", and as few words as will do. What a module
  answers the Assistant's model (`Hands.kt`, the replies in `Module.play` and `control`) isn't interface text:
  leave it exact.
- **The main thread:** Android closes an app that holds it for five seconds, and that's what a "crash" of Tubcal's
  turned out to be (`adb shell dumpsys activity exit-info <id>`, `dumpsys dropbox --print data_app_anr`).
  Things by their key go in a `core/Ledger.kt`, never a `mutableStateMapOf`, which compares the whole map at every
  change of an entry. JSON becomes objects with `JsonElement.to()`, which leaves the main thread. What the bar, a tab or
  Today works out from a list is a `derivedStateOf` in the room's object, with `Core.minute` or `Core.today` when it
  depends on the time.
- `Pull` (`ui/Pages.kt`) asks the heading (`Fold`) before the box for refreshing: that one takes all a list leaves of a drag.
  An endless animation (`Turning`, `Ghost`, `Breathing`) draws for as long as it's composed, seen or not: leave it out
  while it's hidden. `dumpsys gfxinfo <id>` counts the frames; on a page that stands still there should be none.
- **On a phone:** what writes something kept (a score, a vote) is behind a press on "Edit…" or
  a second one, never a drag in a page that scrolls. A list doesn't move under a finger. A button with only an
  icon has a label. Try pages at 360 × 640 dp with text at 130 %. What `input text` types counts as a keyboard, and focus
  then goes to the first thing it finds: a page beside the one you see has to refuse it (`Leafed` in Calendar's `Front.kt`),
  or the pages turn.

Build and try (Android SDK, the NDK in `buildSrc/src/main/kotlin/Tubcal.kt`):

```bash
cd android
./gradlew assembleDebug -Ptubcal.abis=arm64-v8a      # Rust too
tools/put.sh                                         # installs it with every module (ANDROID_SERIAL)
./gradlew assembleDaily -Ptubcal.release=true -Ptubcal.abis=arm64-v8a && BUILD=daily tools/put.sh  # to use, not to work on: Android never compiles a debug build
./gradlew :app:lintDebug -Ptubcal.abis=x86_64        # calls newer than Android 10
tools/bundle.py release OUT && tools/bundle.py check OUT
```

- `tools/try/` has what it was tried with: `emu.sh` (an emulator without sound or microphone, new at each
  start), `look.sh` (presses, types, takes pictures), `desk.sh` (a desktop copy with folders of its
  own), `pair.sh`, `q.sh`, and stand-ins for AniList, Lichess, Bridge and a Matrix server. Never a real account.
- To try an update: build with `-Ptubcal.version=99.0.0`, `tools/bundle.py debug OUT`,
  `tools/bundle.py serve 8130 OUT`, and start a debug build with the extra `feed`.
- To try the Assistant aloud without a voice: `says_to_a_file` (the Assistant's speech tests) writes `ear.pcm`,
  which a debug build hears from `files/rooms/assistant/` in place of the microphone.
- **Releasing:** the `android` job in `desktop.yml` signs with the secrets `TUBCAL_ANDROID_KEY` and
  `TUBCAL_ANDROID_KEY_PASSWORD` (`tools/key.sh make|github`; the original stays on the maintainer's
  computer). Android takes updates only with that key, so losing it ends updates.

## What this was

Tubcal is a single-user, localhost-only media hub: one Flask backend (bound to
`127.0.0.1`) that aggregates YouTube, Reddit, Hacker News, GitHub, and anime
(AniList) into a React SPA, plus an optional fully-local AI "second brain" (The
Archive) over watched videos and a code-editor room (The Composing Room). There
is no multi-user concept, no auth beyond optional per-provider OAuth, and no
cloud component — the only outbound traffic is direct fetches to the platforms
themselves.

The app has three **channels**, chosen at `/` (see "The home screen" below), each a
group of numbered "rooms" in a frame of its own (`frontend/src/components/channels/`):
- **1 Social** — the Edition, the Wire (HN), the Dispatch (Reddit). `SocialFrame`: a
  newspaper section bar across the top (sticky; it sets `--chrome-top` so sticky
  things inside — the Edition's follow bar, the Wire's reader pane — sit under it).
- **2 Coding** — the Composing Room, the Workbench, GitHub. `CodingFrame`: an
  editor-style activity bar down the left and a mono title bar (a path, plus the
  editor's workspace root and tools when you're in it).
- **3 Video** — the Screening Room, the Anime, the Archive. `VideoFrame`: the
  wood-cabinet console down the left (room keys; the room you're in opens its own
  index under it via `PLACES`: `ScreeningIndex`, and the Anime's file tree with your
  AniList account on top, `AnimePlaces` in `components/anime/AnimeTree.jsx`). Folds to
  a rail (`tubcal.hub.console.rail`), becomes a top bar on phones.

`frontend/src/lib/rooms.js` is the canonical registry: `ROOMS` (id, label, short,
color token, route, `default_enabled` — the rooms Settings → Rooms can switch off,
`config.ROOM_IDS` on the server), `FIXED` (the Anime, always on) and `CHANNELS` (which
rooms each holds, in order). Room numbers are computed from position inside the
channel, never hardcoded; `channelRooms`/`channelHome`/`roomOfPath`/`channelOfPath`
are the helpers. Adding a room = an entry in `ROOMS` + its id in a channel + a page in
`pages/` + a route under that channel's layout in `App.jsx` (+ `config.ROOM_IDS`) + its
module (see "Modules" below). GitHub ships off by default. `db.init_db` strips retired
ids from `active_rooms`.

**Modules.** Every room is a module an install can leave out, and so is By topic (`topics`),
a page of the Wire's that isn't a room (`ALL_PAGES` in `lib/rooms.js`: it isn't in Settings →
Rooms or `config.ROOM_IDS`, `db.note_modules` doesn't switch it on, and it `needs` its room);
`modules.ini` (repo root) lists them with the files each owns (`paths`), the rooms it `needs` (the Archive needs
the Screening Room), its pyproject `extras`/`groups`, private `tools` (yt-dlp) and distro
`packages`. Everything not listed under some module's `paths` is the core. A left-out
module's files aren't on disk (install.sh's sparse checkout), so:
- Server: `server/modules.py` — `modules.has(id)`, `installed()`. A module is here when
  chosen (`TUBCAL_MODULES`, set by the launcher from the install record; unset = all),
  its `server/` paths exist and its needs are here. `api/__init__.py`'s
  `MODULE_BLUEPRINTS` registers only installed modules' blueprints; an unknown `/api/`
  path is a JSON 404. Core code imports a module's files only inside a function,
  behind `modules.has()` (`feeds._source`, `subscriptions._source`, `brain.start()`,
  `feed_index.collect_items`, `dev.videos/repos/release`, main.py's YouTube warmers,
  notifier and the anime updater). `/api/health` lists the modules, and `serve_index`
  stamps `window.__TUBCAL_MODULES__` into the page.
- Frontend: `frontend/src/build/modules.mjs` (Vite plugin) builds only chosen+present
  modules (same rules, `TUBCAL_MODULES` from install.sh), defines `__TUBCAL_MODULES__`,
  and resolves any import of a left-out module's file to an empty stand-in.
  `lib/modules.js`: `hasModule(id)` (build ∩ server), `moduleLazy`/`moduleLazyNamed`
  (React.lazy that renders nothing without the module), `missingModules()`. The core
  reaches a module only through `import()`: App.jsx's routes (gated by `has()`), the
  Video console's `PLACES`, the Anime's layout (`components/anime/AnimeSection.jsx`)
  and curtain-call host, Settings' GitHub link panel, the HN/Reddit readers in the
  Edition and `useOpenSaved`. `lib/rooms.js` filters `ROOMS`/`FIXED`/`CHANNELS` by
  module (`ALL_*` keep the full lists) and renumbers the channels, so frames, Home, the
  palette and keys rearrange themselves; a channel with no rooms disappears. Saved
  items from a left-out room stay listed (`savedChannels`) and open on the web or say
  `tubcal add <id>`. Settings → Rooms lists what isn't installed.
- Shared pieces that look like a room's live in the core so others can use them:
  `components/screening/{feed.js,tiles.jsx,SubscribeButton.jsx}`, `components/player/anime/`
  (incl. `watching.js`, `episodeList.js`), `lib/gh.js`, `lib/languages.js`,
  `splitKind` in `lib/format.js`, `components/modals/{AddSubscriptionModal,SafeHtml}.jsx`,
  the bench radio (`lib/radio.js`, `components/radio/`).
- `db.note_modules` (main.py) switches on, in `active_rooms`, a room whose module was
  added since the last start (and on a new DB with an explicit `TUBCAL_MODULES`, every
  chosen room); an existing DB's first run only records.
- `tests/test_modules.py` keeps it honest: manifest paths exist and don't overlap, rooms
  = modules = blueprints, the installer's embedded copy equals `modules.ini`, and no
  static/module-level import crosses into a module from outside (frontend and server).
- The phone has modules too: each room it can have is a split APK of its own beside
  a core APK, so a room left off a phone isn't on it at all. `phone = no` (the
  Composing Room, By topic) keeps a room out of the phone app. A room's phone files
  are in its `paths` too (screens in `android/phone/src`, the vendored scrapers and
  the yt-dlp shim in `android/app/src/main/python`); `phone_pip` lists the pip
  packages its split carries.
  - Gradle (`app/build.gradle.kts`) leaves every room's paths out of the core APK's
    Python (`roomPaths`/`roomExcludes`, read from modules.ini) and packs
    `modules.ini` inside `server/`; the core's pip list has only core packages.
    `tools/rooms.py python` gathers each room's Python (its files + `phone_pip`
    installed as pure-Python wheels for 3.11) into `build/generated/room-python/<id>`.
  - The phone UI builds every phone room (modules plugin, `chosen`), then
    `android/phone/rooms.mjs` follows Rollup's chunk graph: a file only one room's
    screens reach goes to `build/generated/phone-rooms/<id>/web`; it fails the build
    when a room's file is reached without `import()` (moduleLazy, or a route behind
    `hasModule`). Mixed screens are split by room: Read (`readWire/readDispatch/
    readGithub.jsx` + `readKit.jsx`), the readers (`hnPage/redditPage/repoPage.jsx`,
    opened by `discuss.jsx`'s `useOpener`), Search's anime results
    (`searchAnime.jsx`), the player's Archive tab (`player/ArchiveTab.jsx`).
  - `assembleDebug` is finalized by `assembleRooms` (`tools/rooms.py apks`): one
    `room_<id>.apk` per room in `build/outputs/rooms/` (aapt2 link of an asset-only
    feature split, `split="room_<id>"`, same version, zipalign, apksigner with the
    debug key). Assets: `rooms/<id>/` (Python) and `web/` (UI).
  - On the phone Android merges the splits' assets into the app's. `TubcalService`
    copies `web/` and `rooms/` out (stamp: version, install time, split names), and
    `android_main.add_rooms` puts `rooms/<id>` on `sys.path` and its `server/…`
    folders on the server packages' `__path__`. `server/modules.py` reads the packed
    manifest (`pkgutil.get_data`) and counts a module present when its server files
    import (`_importable`), so the installed splits are the installed modules.
    `modules.ADD_COMMAND` is `tubcal phone add`.
  - The UI asks `hasModule` (build ∩ server): tabs, routes, More, Read, Search,
    Saved, the player's Archive tabs; `useOpener` opens a left-out room's item on
    the web. Settings → Rooms lists what isn't installed with `addCommand(id)`.
  - `tests/test_modules.py` checks the phone's seams too
    (`test_the_phone_app_reaches_a_room_only_through_import`).
Saved and Settings belong to no channel: `DeskFrame` (a bar with "Back to <the room
you came from>", remembered per tab in sessionStorage by `useRememberPlace`).
Every frame shares `components/channels/common.jsx`: `ChannelKnobs` (1 2 3),
`PocketButtons`, `SkinButton`, `openPalette()`, `openPocket(tab)`. Pages inside a
frame don't carry a title/blurb header — `SectionHead` given only children renders
just its control bar.

Keys (`components/layout/KeyboardShortcuts.jsx`): `Space g s/c/v` the channels,
`Space g a` the Anime, `Space g h` home, `Space s` / `Space ,` the Saved / Settings
drawer; `g` + letter jumps rooms. Space stays native in text fields, the editor, the
expanded player, media, and keyboard-focused controls. An element marked
`data-kbd-scope` (the drawer) confines h/j/k/l to itself.

**Saving** works on everything, and it all lands in one place:
- One `saved` table (`db.add_saved`/`update_saved`/`list_saved`), API `GET/POST
  /api/saved`, `PATCH /api/saved/<id>` (`note`, `done`), `DELETE`. Entries are
  feed-item-shaped and stored whole. A POST carrying `saved_at` (an Undo) keeps that
  date. Tests: `tests/test_api.py`.
- `lib/saveable.js` builds the items that aren't platform feed items (anime titles,
  characters/staff/studios, threads, archive moments, playlists, YouTube channels,
  subreddits, editor files, Workbench podcasts/posts/manuals, any page) and says what
  each is: `kindOf` (from `extra.kind`, else the platform), `KINDS` (label + channel),
  `channelOfItem`, `toneOf`.
- `SaveButton` (`components/ui/ItemActions.jsx`) works inside links and clickable
  tiles (it keeps the click), offers Undo when taking something off, and has a
  `label` pill form for headers. `useSaved()` has `toggleSaved`, `addSaved`,
  `removeSaved(ids, {undo})`, `updateSaved(id, {note|done})`; `toast()` takes an
  `{action}` for the Undo button.
- The drawer (`components/pocket/Pocket.jsx`, mounted once in `App.jsx`): Saved (save
  this page, find, open in place, done/remove) and Settings (skins, common switches,
  every section). `components/saved/useOpenSaved.jsx` opens any entry the right way
  (player, Reddit/HN/repo readers, the bench radio, in-app route, new tab) for the drawer, the Saved
  page and the command palette (which also searches saved entries).
- `pages/SavedPage.jsx`: a catalogue by channel → kind with counts, To do / Done,
  search over titles, sources and notes, sort, shelves (each kind its own layout) or a
  dense list, notes, select-many, and Export (`lib/savedExport.js`: what's shown, or
  what's selected, as a Netscape bookmarks file foldered by channel → kind, Markdown
  with done ticks and notes, or JSON; built in the page and handed to the browser's
  download, no endpoint). "Bring back an export" (in that menu, and on the empty page)
  posts a JSON export to `POST /api/saved/import`: one transaction, what's already here
  wins (notes included), kept dates and done marks carried over, and since the file comes
  from outside, a `url`/`thumbnail` that isn't http(s) or an in-app path is dropped. All
  view state in the URL.
- The editor opens `/editor?open=<path>` over the restored session; `<leader> b` and
  the tab strip's bookmark save the current file. The phone's Saved screen routes the
  new kinds by `kindOf` and hides desktop-only ones (files).

**The home screen** (`/`, `pages/Home.jsx` + `components/home/`) answers "what now?"
before "where to?":
- A greeting ("Late night" from 23:00), then one sentence of links saying what's waiting: new uploads, episodes
  of shows still airing, who's live, what airs next, today's paper.
- `TheSet.jsx` is a TV. Its screen is tuned to the first entry of the "pick up" queue.
  Videos and your shows' next episodes are ordered by when you last touched them
  (`watched_at` on `/youtube/continue` vs AniList's `updated_at`), topped up with fresh
  uploads. The presets below the screen are the rest of that queue: hover/focus tunes,
  press plays. The side panel holds a clock, the three channel knobs (keys 1/2/3,
  ignored while the player or editor owns the keyboard), a "coming up" slip (live
  streams, premieres, your shows' next airings) and the grille with the `tc-wordmark`
  plate. Search, Saved and Settings sit beside the greeting.
- `Guides.jsx`: Social shows today's paper plus its rooms; Coding the files left open
  in the editor (`/editor/state`), the Workbench's languages and its rooms; Video (full
  width) the newest uploads beside your AniList shelf counts, this season's six most
  popular and the Anime's doors. Each foot links to Saved filtered to that channel.
- Late (your quiet hours, else 23:00–05:00) a nightcap under the summary offers to
  let the set sleep after the next thing you play (the sleep timer's end mode), and
  says so while any sleep timer runs.
- `lineup.js` builds all of it from reads the rooms already make and cache, so the
  page adds no new endpoints.
- The screen and guides use `overflow: clip`, not `hidden`: their glow and cover wall
  spill past the edges, and a hidden box is still a scroll container that focus and
  h/j/k/l's `scrollIntoView` would scroll.
- **3D objects** (setting `objects_3d`, Settings → Appearance and the drawer; desktop
  only; the installer's `3d` option) turns the set and the guides into one box,
  `TheBox.jsx` + `box.module.css` (its turning is `lib/turntable.js`, shared with the
  Wire's By topic machine; `lib/objects3d.js` `useObjects3d()` says whether it's on):
  the set on the front (`TheSet inBox`; its knobs and 1 2 3 still go into the
  channels), each channel's guide (`inBox`: a `<div>`, no room keys or Anime doors) on
  a side of its own beside a strip of its rooms with their places
  (`Sides.jsx`). The facing side is `?side=`. Geometry is CSS: every side in one grid
  cell (the box is as tall as its tallest side), placed by `rotateY(i·360°/n)` and
  pushed out by the apothem in `cqw` of the stage. Script moves only `--turn` and
  each side's `.shade` opacity; `--turn`/`--lift` are `@property` with `inherits:
  false`, so a frame restyles the cube, not everything on it. At rest (the stage's
  `data-still`, which `lib/turntable.js` sets once a turn has stopped and been set down,
  and drops at the first move) the box leaves 3D altogether and the facing side is a
  plain page: text under a 3D transform is painted into a texture and resampled, which
  blurs it in a real browser (Firefox most; headless screenshots don't show it). Turning: drag (pointer
  capture, the click after a drag swallowed), a sideways wheel, ←/→ (not on a tile),
  Tab with nothing focused, the side tabs, 1 2 3 / 0 on a channel's side (Home; a
  number again goes in), and h/l at a side's edge (KeyboardShortcuts fires
  `tubcal:kbd-edge`, and skips tiles under `[inert]`). Sides not facing you are
  `inert`. `serve_index` stamps
  `<html data-3d>` for the first render. `db.note_install` applies the installer's
  answer (`TUBCAL_3D` from install.conf's `OBJECTS_3D`) only when it changes, so a
  switch flipped in Settings stays. Tests: `tests/test_objects_3d.py`.

**The Android app lives in `android/`**: a Gradle project with Chaquopy and Kotlin
(`app/`), a separate phone UI (`phone/`, Vite + React) and tools (`tools/`).
- Nothing desktop is copied there. Gradle's `syncDesktopPython` packs the root
  `server/` and `main.py` (as `desktop_main.py`) into the build.
- `phone/` imports `frontend/src` in place as `@pc`. Its `resolve.dedupe` keeps
  every npm package coming from `android/phone/node_modules`.
- Gradle's `buildPhoneUi` builds it into the APK's assets.
- So a change to `server/` or `frontend/src` reaches the phone on its next build.
  A desktop markup change can break the `pc_<dir>_<file>__<class>` overrides in
  `android/phone/src/styles/phone.css`.
- Server code must also run on the phone's Python 3.11.
- Heavy optional imports stay lazy (Chaquopy has no wheels for many).
- `android/app/src/main/python/` holds only the Android shims and the vendored
  anipy_api/weeb_cli, with their LICENSE and NOTICE.
- Build: `cd android && ANDROID_HOME=~/Android/Sdk ./gradlew :app:assembleDebug`
  (the core APK, then a split APK per room in `app/build/outputs/rooms/`). Every
  room: `adb install-multiple app/build/outputs/apk/debug/app-debug.apk
  app/build/outputs/rooms/*.apk`; chosen rooms: `tools/release.sh --dry-run`, then
  `tubcal phone --apk android/app/build/release`.
- `android/tools/sync-data.sh` moves user data between the desktop and phone
  databases.
- `android/tools/release.sh` publishes the core APK, the rooms' APKs and
  `tubcal-phone.txt` as GitHub release `phone-v<versionName>` (marked latest),
  which `tubcal phone` installs from. Raise `versionCode`/`versionName` first. Every release must come from the same machine's
  debug key, or phones can't update in place.

## The terminal interface (`tui/`)

A third client beside the web UI and the phone: `uv run python -m tui [room | link]`,
or `tubcal tui` when installed (`play <link>` / `tubcal play` plays without the
interface; `--private` records nothing). Textual, textual-image, Pillow and httpx come
from the `tui` dependency group (in `default-groups`; note `uv sync` drops extras you
don't name: use `--all-extras`); install.sh adds `--group tui` with its `tui` option.
- **Only a client.** It talks to the local API through `api.LoopbackOnly`, an httpx
  transport that refuses any non-loopback host, and never imports `server/`
  (`tests/test_modules.py`). The private session is one gate in `api.Api`
  (`record_open`/`record_progress`) and `state.State` (which also keeps the radio's
  places out). `Api.get(path, /, …)`: `path` is positional so a query can be `path=`.
- **Before Textual starts** (`__main__.py`): `terminal.probe()` sends one burst
  (OSC 10/11/4, the kitty graphics query, DA1) and reads the replies in raw mode;
  once Textual runs its input thread would swallow them. `prepare_env` sets
  `COLORTERM=truecolor` when kitty graphics answer: the user's st (gh0stzk's build
  has the st-graphics patch) speaks it, doesn't set COLORTERM, and at 256 colours the
  image id carried in the placeholders' 24-bit colour is rounded away. `ESCDELAY=25`.
- **Colours** (`theme.py`): every role is solved for a contrast target against the
  surface it sits on (dim 4.5, faint 3, rule 1.6, surfaces 1.15/1.28; hues lifted in
  OKLab until readable), never a fixed mix. No palette → ANSI names, reverse, bold.
  A rice switch recolours st live (`xrdb -merge`, USR1), so focus-in re-reads xrdb.
  Each hue also has tinted surfaces (`wash:`/`wash2:` in `ui/paint.style`, as light as
  surface/surface2, so the tones solved for those still read) and a tinted rule
  (`rule:<hue>`): the selection band takes the room's tint, headings its hue. Names
  (channels, subreddits, sites, repos, commenters) get a steady hue of their own
  (`theme.source_hue`, `paint.who(name)`). Spacing is `spacing` in tui.toml: comfy (the
  default: a blank line after each two-line item, under the tabline and the winbars,
  over the statusline, padding in panes) or compact; `paint.LOOK`, set by the app.
- **Keys** (`keys.py`): one table of sequences → actions, counts, no prefix that is
  also an action (so nothing waits for a timeout), rooms push a layer. Textual's own
  bindings are off (`inherit_bindings=False`, no palette). Don't name things after
  Textual internals: `App._ready`, `App.run_action`, `Widget.loading`, `Widget.query`
  all broke something once. The layers are rebuilt in one place, `app._rebuild_keys`:
  global, then the room's (with the Saved drawer's over it), or a page's instead.
  - which-key (`ui/chrome.WhichKey`, after 300 ms): every key that can follow, from
    `Keys.next_hints()` (group sizes; a room's own keys in its hue), in columns across
    the bottom with the chord in the top edge. Backspace takes a key of the chord back;
    `?` mid-chord opens the keys page on that chord. `keys.written()` is how keys are
    shown to people ("Space pz", "gg", "C-d"); `SECTIONS`/`section_of` sort the global
    keys for the keys page (tested: every global action has a section).
  - VISUAL (`V`/`v` in an `ItemList`): `anchor` + cursor make the range, movement
    stretches it, any other key ends it first. `s` saves (or, all saved, unsaves),
    `a` queues (`room.playable_of`), `y` copies links, and `d`/`x` run what `dd`/`x`
    run in that room (looked up in the key table) on every row via
    `room.handle_many(action, rows)`. Rows become items through `room.item_of(row)`
    (None for places). One `u` undoes a batch (`("batch", [...])` on the undo stack).
  - Your keys: `[keys]` in tui.toml (vim notation, `""` unbinds), `[keys.<room id>]`,
    `[keys.saved]`, `[keys.visual]`; `keys.remap` checks them (unknown action, digits,
    a key that hides or is hidden by another) and the app says what was wrong.
- **Pages** (`tui/pages/`, drawn by `ui/sheet.py`): a page over the room, in a stack
  (`app.open_page`, `q`/`h` back to the one before, a room jump closes all). A page
  gives `rows()` (`Section`, `Entry` with a key column, figure, a second line and
  `more` shown while selected, `Note`), its own keys (`binds()` over `pages.COMMON`:
  Enter `activate`, `+`/`-`) and `handle()`; the sheet's body has ItemList's methods
  (move, go, page, search…), so the app's movement code moves it, Tab jumps sections and
  `/` filters as you type (Esc clears). The pages: Keys (`?`, `:keys`, `:map`: here,
  everywhere's by section, VISUAL, the drawer, pages, the command line, the finder,
  mpv, every room's own, built unmounted to ask; Enter runs a key), Commands (`:help`,
  `:help <cmd>`), Settings (`Space ,`, `:settings`, `:set` alone), Playing (`Space q`,
  `:queue`, `:sleep` alone: queue `dd`/`u`/`J`/`K`, quality, the radio, the timer),
  Following (`:following`, `:follow`/`:unfollow` with nothing selected: `dd`/`u`/`a`),
  and Messages, checkhealth, About and the OAuth steps (`pages/info.py`).
  - `tui/commands.py` is the one list of `:` commands (`:help`, Tab, the hint on the
    right of the command line); a test checks `run_command` runs every name and alias.
  - `tui/prefs.py` is the one list of settings for the Settings page and `:set`
    (`name=value`, `name`, `noname`, `name!`, `name?`): the server's (speed, volume,
    subtitles, quiet hours, the Anime's sub/dub/skip/sync, where the Wire and the
    Dispatch open; `PUT /settings`, put back if refused) and tui.toml's
    (`config.write_value` changes one line, keeps comments and `[keys]`, checks the file
    still parses). `app.pref_changed` applies speed, volume and subtitles to what's
    playing. The player keeps the app's own `settings`/`cfg` dicts (it once got an
    empty copy, so none of the server's playback settings reached mpv).
  - Tests: `tests/test_tui_pages.py`; snapshots `keys-`, `help-`, `settings-`,
    `whichkey-`.
- **Rooms** (`rooms/__init__.py`) mirror `lib/rooms.js` (ids, channels, order, so the
  numbers match; tested). A room with a terminal screen has `tui/rooms/<id>/` in its
  module's `paths` and is imported through importlib only when `/api/health` lists
  it; a room without one would draw `WebRoom` and open in the web UI (`↗`, `O`).
  Every room has one now:
  - Home (`rooms/home/`, core; where it opens): the web's pick-up queue
    (`lineup.js`), Coming up, a line per channel, each part loaded on its own.
  - The Screening Room (Latest/Live/Continue/History/Search, index pane ≥140
    columns, preview ≥90).
  - The Anime (`rooms/anime/`): shelves, a title page with the episode tape and the
    episodes (titles past your next one veiled), `+`/`−` your place, Sub/Dub per show.
    `tui/anime.py` mirrors `watching.js`/`episodeList.js`/`animeItem` (tested against
    episodeList.js under node) and holds `Shows`, the list/details/episode cache both
    rooms share; it gives the player the next episode (`player.follow`).
  - The Wire (`rooms/hackernews/`): HN's six lists + search, board beside the reader
    from 120 columns; heat cell, "+N" comments since your last visit (kept in
    `tui.json` `wire_seen`, as `seen.js` keeps its own). The Dispatch
    (`rooms/reddit/`): Hot/New/Top + search, a subreddit index from 140 columns, says
    when it's on RSS without an account. Both read through `ui/thread.ThreadView`
    (rails per depth, `za/zM/zR`, `[[ ]]`, `]n [n`), whose bodies go through
    `ui/html.py` (an allow-list walk like `HnHtml.jsx`; Reddit's escaped HTML undone).
  - The Edition (`rooms/edition/`): one column ≤76 cells (`ui/units.UnitView`),
    nameplate + `═`, lede/columns/In Brief by room; Enter opens a story's source where
    it lives (`3⏎` the third), `]n` next unread (`edition_read` in `tui.json`, a month),
    `[p ]p` papers.
  - `Space f` (`ui/finder.py`): rooms and places, saved items, and `/api/search/all`
    after a pause. `app.open_item` opens anything where it lives; `app.in_room(id, fn)`
    defers `fn` until a just-opened room has mounted (calling it at once fails).
  - The Saved drawer (`ui/drawer.py`, `Space s`): To do/Done/All by channel → kind
    (`tui/saved.py` mirrors `saveable.js`'s KINDS, tested), Enter opens an entry the
    way the web does (a moment plays its video from `extra.t`, a podcast tunes the
    radio, a file opens in the Composing Room), `x` done (`done_at`), `i` the note,
    `dd` with undo.
  - The Workbench (`rooms/dev/`): per language (index pane, `]l [l`) Podcasts, Talks,
    Change log, Repos, Manuals; saved shapes mirror `podcastItem`/`devPostItem`/
    `docItem`. Podcast art is a non-platform host (`/api/img`'s guarded path).
  - The Archive (`rooms/archive/`): Search (`:ar`), Ask (`:ask`, or `i` in your
    editor; POST `/brain/ask`, 300 s), Library → a transcript (`/brain/doc/<id>`
    chunks); any timed row plays from `t_start` or seeks the video already playing;
    `s` saves a `momentItem`.
  - GitHub (`rooms/github/`): Inbox (`Space t a` the read ones) and Work; Enter reads
    `/thread/<n>` in the side pane and marks the notification read, `i` comments
    (the last comment quoted under the scissors), `x` read, `dd` done sent after 5 s
    so `u` can take it back (GitHub has no undo). Under the list, when the room has
    rows to spare, your contribution calendar (`calendar.py`: a column a week, the
    levels as shades `·░▒▓█`, the year's total and your run of days).
  - The Composing Room (`rooms/editor/`): the web editor's session tabs (paths
    relative to `/editor/status` `root`, checked to stay inside it) and git's
    changes beside them; Enter opens one with `editor.open_file` (your editor as
    you use it).
- **Writing** (`tui/editor.py`): `compose()` puts a draft in a 0600 file in the
  0700 `$XDG_RUNTIME_DIR/tubcal`, runs the editor in `App.suspend()` (`run_editor`,
  which tests replace), and returns None when the file came back unchanged; context
  goes under a scissors line and is cut off. Editor: config `editor`, `$VISUAL`,
  nvim, `$EDITOR`, vi; nvim gets `-n -i NONE`, `setlocal noundofile`, the clipboard
  cleared (again on LazyVim's VeryLazy) and persistence.nvim stopped. Back from the
  editor, `app.after_suspend()` redraws every `Well` (the terminal may drop kitty
  images).
- **Pictures** come through `GET /api/img?u=` (`server/api/img.py`, core): platform
  image hosts (exact or dot-suffix) through `anon_session`; any other host only when
  every address it resolves to is public (`public()`: not loopback, private, CGNAT,
  link-local, reserved, multicast; IPv4-mapped judged as IPv4), and then fetched by
  `pinned_get` from that very address (urllib3 pool on the IP, the name kept for SNI,
  the certificate and Host), so a rebinding name can't steer it inside. Ports 80/443,
  no credentials, redirects followed by hand and each hop checked the same way,
  raster only by magic bytes (never SVG/HTML), 5 MB, six at a time, nosniff + a
  sandbox CSP (`create_app` now appends `frame-ancestors` to a response's own CSP),
  navigations refused. `tui/images.py` caches in `$XDG_CACHE_HOME/tubcal/img` (0700,
  sha256 names, 200 MB, a week; memory only in a private session) and cuts each to
  its well's pixel size (YouTube's hqdefault letterbox cropped). `ui/picture.Well`
  reserves the size, shows a slate, and loads 120 ms after the selection settles;
  textual-image draws it (kitty placeholders in st, sixel, else half-blocks), its
  terminal probe seeded from ours (`terminal.seed_textual_image`).
- **Playback** (`media/`): one mpv over JSON IPC (socket in `$XDG_RUNTIME_DIR/tubcal`,
  0700), started at the first play. YouTube plays the server's HLS master (one
  extraction, healed URLs, mpv only talks to 127.0.0.1); `youtube_player = "ytdl"` is
  opt-in. `/history` is posted before `/progress` (else the row is filed as YouTube),
  progress every 5 s and on pause/end; resume at pos−2 under 95 %. `tubcal.lua` sets
  chapters, shows the skip-opening cue (binds `s` only while shown) and sends `N` back.
  The user's mpv config and MPRIS script stay; mpv keeps no watch records of its own.
  `Mpv` reads answers on one thread and hands events, in order, to another (`_dispatch`),
  so a handler may ask mpv something and wait (the player sets force-window on `idle`;
  the video and the radio pause each other). Handling them on the reader once made it
  wait 5 s for an answer only it could read: "mpv didn't answer observe_property" or a
  late first play. Tests: `tests/test_tui_mpv.py` (a stand-in mpv over the socket).
- **Reload** (`ZR`, `:reload`; `tui/reload.py`): starts again in place and reads
  everything again, with what's playing still playing.
  - The app has the sleep timer, the radio and the player hand over (`hand_over`: a
    fade gives the volume back, progress is posted synchronously, `Mpv.keep` shuts the
    socket down without quitting mpv), writes a 0600 note beside the sockets (room,
    private, the item, the queue, the radio episode, the timer) and exits with `Reload`.
  - `__main__` then `execv`s `python -m tui` from the package's folder (as the launcher
    runs it). Same pid: mpv stays its child, and its socket name stays.
  - The next run reads the note once (path in `TUBCAL_HANDOFF`, popped at once), takes
    the players back (`Mpv.adopt`: only its own child, on its own socket name), and
    asks the server to mark YouTube's and the Anime's caches out of date
    (`/refresh?scope=youtube|anime&keep=1`), so lists, episodes and your AniList list
    are fetched again while the old copies stay as the fallback. Watched marks, Saved
    and settings are read at start anyway.
  - Tests: `tests/test_tui_reload.py`, the `ZR` pilot test in `tests/test_tui_app.py`.
- **The radio** (`media/radio.py`): podcasts on a second, window-less mpv
  (`Mpv(name="radio")`, its own socket), audio straight from the podcast's host
  (http(s) only), as the browser's `<audio>` does. Places as `lib/radio.js` keeps
  them: 40, newest first, heard = the last 30 s, in `tui.json` `radio`. One sound at a
  time: each player's `on_audible` pauses the other. `Space r r/l/h/x`, `:radio`.
- **The sleep timer** (`media/sleep.py`): one for both players. `:sleep 30|1h30|end|off`,
  `Space p z`. Minutes: the audible mpv fades over the last 12 s (a thread steps the
  volume), then everything pauses and the volume goes back. `end`: a player's
  `on_end` returns True, nothing follows and the others pause.
- Local files: `~/.config/tubcal/tui.toml` (terminal-only options), `$XDG_STATE_HOME/
  tubcal/tui.json` (room, views, seen marks, `wire_seen`, `edition_read`, `radio`; no
  titles; a key must be in `State`'s defaults to be read back). `:history clear` forgets
  the read marks and podcast places. Tests: `tests/test_tui_*.py`, `tests/test_img_proxy.py`
  (the app end to end with Textual's pilot against `create_app()` via
  `httpx.WSGITransport`). `tests/test_tui_snapshots.py` keeps screens as pictures
  (`tests/snapshots/tui/<name>.svg` + `.txt`) in four palettes on a frozen clock;
  `TUBCAL_SNAPSHOTS=update` takes a change. Try it against
  `.autoloop/tools/harness.py` with `TUBCAL_PORT`; real-terminal shots: a floating
  `st -c <class>` + `maim -i`, keys through a pty relay reading a FIFO (X key events
  stopped reaching st on 2026-10-28; see papercuts).

## The Linux installer

`install.sh` (repo root) installs Tubcal for a user on most distros. Run from a
checkout it sets that checkout up *in place* (its `data/` stays the data); piped
from curl it clones into `~/.local/share/tubcal/app`. It is one bash script that
re-execs itself from `sh`, and it keeps its own state in `$TUBCAL_HOME`
(`~/.local/share/tubcal`):
- `install.conf` is the install record. The installer writes it and the launcher
  sources it. `MODULES` is the rooms installed, `KNOWN_MODULES` every room there was
  to pick (a room newer than the record gets its default). A record without `MODULES`
  predates modules: every room, the Archive per `ARCHIVE`.
- `bin/` + `tools/` hold the private yt-dlp, installed with `uv tool`. A
  `yt-dlp.conf` beside its package adds `--js-runtimes node:<abs path>`, so YouTube's
  JS challenges solve without Deno. Tubcal finds this copy first because the
  launcher puts `bin/` first on PATH, and the launcher upgrades it at most daily.
- `node/` is a private Node, only when the distro's is missing or below 20. It is
  checksum-verified against nodejs.org's SHASUMS256.
- `bin/uv` is a private uv, only when no uv ≥ 0.8 exists.

The menu lists the rooms by channel (from `modules.ini`; piped from curl, from the
copy in `embedded_manifest` at the end of install.sh, which must match) and the
options `web`/`tui`/`desktop`/`autostart`/`extras`/`3d`. Picking a room brings what it needs; dropping
one drops what needs it. Defaults: every room but the Archive, and GitHub is off in a
clone (on in your own checkout). Flags: `--rooms LIST` (exact), `--with`/`--without`
(rooms or options), `--add`/`--remove` (what `tubcal add/remove` run), `--list`. The
`tui` option (record `TUI`; on by default where mpv already is) adds `--group tui` to
the sync, mpv to the extras (`extras_packages`; not on EL, where it's third-party
only) and a `check_tui` step that imports textual, Pillow and httpx but only looks
textual-image up (importing it queries the terminal).

**Only the terminal interface** (`--tui-only` = `--with tui --without web`; record
`WEB=0`; a record without `WEB` had the web interface):
- `interfaces()` keeps one of `web`/`tui` on (in the menu, switching one off brings
  the other back; `tubcal remove` refuses instead) and locks `3d` off without web.
- No frontend build; the sparse patterns leave out `frontend/` but
  `frontend/public/icon-512.png` (the menu entry's icon); in a clone the git-ignored
  `node_modules`/`dist` go too (`remove_web_build`).
- Node.js only when `needs_node` (web, or the Screening Room's yt-dlp, whose YouTube
  challenges run on it); a private Node nothing needs is removed.
- The launcher exports `TUBCAL_WEB=0`: `config.WEB` is False, every non-API path is a
  short page pointing at `tubcal tui` (also where `:link`'s OAuth lands,
  `/settings?connected=`), and `/api/health` has `web: false`. Plain `tubcal` runs
  `tubcal tui`, `tubcal open` says why not, and the menu entry is `tubcal tui` with
  `Terminal=true` (`@OPEN@`/`@TERMINAL@` in the template).
- `tubcal add|remove` take the options too (`web`, `tui`, `desktop`…; `option_id`).
- Settings' essentials are in the terminal (`tui/accounts.py`): `:follow`/`:unfollow`,
  `:link`/`:unlink` (AniList, Reddit: OAuth through the browser; GitHub: the gh CLI or
  a token), `:room on|off`, the Settings page (`Space ,`, with or without the web
  interface; its "The rest of Settings ↗" row opens the web's) and `:about` (the
  licence and THIRD_PARTY_NOTICES.md, for GPL §5d).
  Tests: `tests/test_terminal_only.py` and the pilot tests in `tests/test_tui_app.py`.

The files:
- A clone is `git clone --filter=blob:none --no-checkout --depth 1`, then
  `apply_rooms` writes non-cone sparse patterns (`/*` minus each left-out room's
  paths, minus `[elsewhere]` = android/ and docs/) and checks out. Adding a room
  re-includes its paths; git fetches the missing blobs.
- Your own git checkout gets the same patterns via `git sparse-checkout reapply`
  (2.27+; changed files stay, untracked files are never touched) or `disable` when
  every room is back. A non-git folder keeps its files; the build and server still
  leave the rooms out.
- `uv sync --no-default-groups` + each room's `--extra`/`--group`; `npm run build` with
  `TUBCAL_MODULES`; yt-dlp only with the Screening Room (removed with it).

Distro packages come first when there is root, and the plan shows them before
anything runs. Fedora (and so Fedora Asahi Remix, aarch64 with 16K pages) gets
Fedora's own `nodejs`, `uv` and `python3.13`. apt/EL/Leap always use the private
Node. Every binary is smoke-tested after install, and The Archive extra is
import-tested and dropped (with a warning) when it can't load. The run ends with a
self-test: the Flask test client against a temp `DATA_DIR`, as in
`tests/conftest.py`.

**The phone.** `install.sh --phone` (what `tubcal phone` runs, and what an
interactive install offers at the end when it sees a phone) puts Tubcal for Android
on a phone over adb:
- From the repo's latest GitHub release: the core APK, one APK per room and
  `tubcal-phone.txt` (version, code, sha256, size, min_sdk, abis, rooms; read line
  by line and checked, never sourced), all written by `android/tools/release.sh`.
  `TUBCAL_PHONE_URL` points elsewhere.
- Phones are found in sysfs (an ff/42/01 interface: USB debugging on; an "MTP"
  interface only: off) and in `adb devices -l`. During an install adb is asked only
  when sysfs shows a debugging phone or adb's server already runs; a server the run
  started is stopped on exit.
- `phone_ready` waits (q stops it, five minutes at most) and says what to do for
  each state: debugging off, unauthorized, no permissions (udev), no adb (the distro
  package, asked first). Several ready phones: a chooser, or `ANDROID_SERIAL`.
- The phone's SDK and ABIs are checked against the release before anything is
  sent, and adb's failure codes become sentences. `--replace` uninstalls first (a
  copy signed with another key; it deletes the phone's data).
- Rooms, as on the desktop: the same menu (minus `phone = no` rooms and the
  options), needs and flags. With `--phone`, `--rooms/--with/--without/--add/
  --remove/--list` are the phone's (`tubcal phone rooms|add|remove`). The choice
  starts from the splits installed (`pm path`: `split_room_<id>.apk`), else every
  room (a Tubcal older than `PHONE_SPLIT_SINCE`, 16), else this computer's install
  record, else every room but the Archive and GitHub. The install-time offer gives
  a phone without Tubcal this computer's rooms; one with Tubcal keeps its own.
- Nothing is downloaded to the computer: `phone_stream` pipes each APK from the
  release (curl) into `adb shell pm install-write -S <size> <session> <name> -`,
  taking its sha256 on the way (checked before `pm install-commit`; any failure
  abandons the session). A phone without this release gets one session with the
  core and the chosen rooms (`pm install-create -r`); one that has it only gets
  the rooms added (written) and taken away (`pm install-remove`) in an inherit
  session (`-p com.tubcal.app`). Rooms can't be added to a phone with another
  version (splits must match the core's versionCode). Android stops the app for
  the change; one that was running is started again.
- `tubcal-phone.txt` has `rooms=` and `room.<id>=<sha256> <size>`; the files are
  `tubcal-phone-core.apk` and `tubcal-phone-room-<id>.apk` (so an older installer
  asking for `tubcal-phone.apk` fails instead of installing a roomless app).
  `--apk DIR` installs from the folder `release.sh --dry-run` writes (a `file://`
  base for the same code).

`packaging/linux/` holds the templates it renders (`@TUBCAL_HOME@`, `@BIN@`):
- `tubcal` is the launcher (plain `tubcal`: `open`, or `tui` without the web interface):
  open/start/stop/status/logs/update/rooms/add/remove/tui/play/
  phone/autostart/uninstall/run. It exports `TUBCAL_MODULES` from the record for the server.
  It uses systemd `--user` when available (`TUBCAL_SYSTEMD=0` opts out), else a
  pidfile plus `setsid`. It identifies a running Tubcal by `/api/health`.
- `tubcal.desktop` and `tubcal.service` are the menu entry and the user unit.

`tubcal update` = `git pull --ff-only` (skipped when the tree is dirty) +
`install.sh --update`, which never asks for root. Test the installer in containers
(e.g. `docker run … sh install.sh --yes`), never against your real `$HOME`.

## The desktop app in a Linux app menu (`desktop/linux/`)

`desktop/linux/install.sh` builds the desktop app (`cargo build --release --locked`)
and installs it for the user: `~/.local/bin/tubcal-desktop`, the menu entry
`tubcal-desktop.desktop` (rendered from the template beside it: `@BIN@`, `@EXEC@`,
the path unquoted when it can be) and the icon (`ui/app-icon.png`) in the user's
hicolor theme, then refreshes the desktop database and the icon cache. `--no-build`
installs the release build already there, `--uninstall` takes it out. The entry is
"Tubcal (Videos and Anime)", so it reads apart from install.sh's web entry "Tubcal
(Media Hub)"; `StartupWMClass=tubcal-desktop` is winit's class (the binary's name).
The installed copy is a copy: rebuilding doesn't change it. It finds its server the
way any build does (`server.rs`: the `tubcal` launcher, else the checkout built into
it, `TUBCAL_REPO`, or `~/.local/share/tubcal/app`). install.sh doesn't offer the
desktop app yet. The released AppImage (below) adds its own entry, "Tubcal"
(`tubcal-appimage.desktop`), so a computer with both has two.

## The desktop app's News room (`desktop/src/news/`)

Any RSS/Atom/JSON feeds you add, laid out as a paper. Unlike the rest of the desktop
app (and unlike the web's Wire/Edition, which it shares nothing with), its backend is
Rust inside the app: it fetches feeds and article pages itself and never asks the
Python server for news. The server is used only for what every room shares: pictures
(`/api/img`) and Saved (`POST /api/saved`, kind `article`, platform `news`).
- `net.rs`: two ureq agents (rustls). A feed you added is fetched wherever it is (your
  LAN included); an address a feed named (an article page) only when every address
  its host resolves to is public (`PublicOnly`, a ureq `Resolver`, so the connection
  goes to the checked address, redirects included; skipped behind a proxy). No
  cookies; conditional GET (ETag/Last-Modified); size caps; `html_text` decodes by
  header or `<meta charset>`.
- `feeds.rs`: feed-rs into `Fresh` stories (id = `news:` + sha of the link; summary
  dropped when it's only "Comments" or HN-style counts, which go to `counts`); a page
  instead of a feed is searched for `<link rel=alternate>`, then the usual paths
  (`/feed`, `/rss`, `/atom.xml`…); OPML in and out.
- `store.rs`: one lock. `state/news.json` (feeds, read marks, written on every
  change) and `cache/news-stories.json` (stories, after each look). A first look at a
  feed marks all but its 30 newest / last week read. Stories that left the feed stay
  `keep` days.
- `article.rs` + `blocks.rs`: the reader's text. The feed's own HTML when it has ≥150
  words (setting `whole`: short/always/never), else the page through dom_smoothie
  (Readability) into `Block`s (text/head/quote/code/picture/video/rule). Every
  character from a page is escaped before it becomes Slint Markdown; `blocks.rs`
  tests that nothing a page writes parses as markup. Pages kept 14 days in
  `cache/news-pages/`. "Read ahead" fetches the newest unread pages of headline-only
  feeds (and of feeds whose pictures are < 600 px) for a picture and a dek.
- `mod.rs`: routes `news`, `news-latest`, `feed:<id>`, `story:<id>` (the reader moves
  between stories with `nav::replace`, so Back goes to the paper). The front page is
  laid out once (`Front`) and only re-laid out on new stories, `r`, or coming back to
  the room, so reading dims a story in place. One feed: its name isn't repeated on
  every line (`ONE_FEED`). Looks every `every` minutes while the app is open.
- UI: `ui/pages/news.slint` (masthead with the 72-season calendar from `season.rs`,
  front page, lists, the reader with its folded rail), Settings → News (`06`), the
  sidebar's FEEDS. Keys: j/k cursor (or next story in the
  reader), J/K part, Enter/o, m, s, A, u, r, 1/2, `g n`; reader: Space (then the next
  unread), o, c, y, l, +/−.
- Tests: `cargo test --bin tubcal-desktop news::` (the live one: `news::live --
  --ignored`).

## The desktop app's Films & Series room (`desktop/modules/films/`)

Films and series through Stremio add-ons (rebuilt 2026-12-29; the module's id is still
`films`). No key and no account. Still pages in dark frames, a band of paper beside the
large one with 映画 or 番組 at its foot, Gilda Display titles, posters as sleeves. The
header of each file in `src/films/` says what it does; what isn't obvious:
- **Keys.** `movie:tt…` or `series:tt…` names a title. What *plays* is a film's key or
  `"series:tt0098936 tt0098936:1:2"` for an episode. Lists, places, streams and what's
  synced with the phone all go by these. Old Wikidata ids (`movie:Q…`) are turned into
  them as they're met (`settle`).
- **Where things come from.** `addons.rs`: Cinemeta, OpenSubtitles, WatchHub and Public
  Domain Movies come with Tubcal, the rest are the user's. `ways.rs` lists what there is to
  play by where it's from: files in the user's folders, the Internet Archive, each add-on.
- **Only legal sources are built in.** The Archive is asked only for films Wikidata calls free
  where the user is (`free.rs`; `shape::free_words`), and its item must mark itself free too
  (`ia::free`). An upload's own "public domain" mark proves nothing: the Archive has Alien marked
  so. No add-on for unlicensed streams is suggested; Stremio's own list is shown as other people's.
- **An add-on's link can hold a sign-in.** It's never shown, logged, synced, sent to the Assistant or
  handed to Kotlin. Only its host and name are. Everything an add-on says is cleaned
  (`meta.rs`, `streams.rs`): addresses must be public HTTPS, and its headers, trackers and launch
  links are dropped.
- **P2P** is a module of its own (`p2p`). Without it, or with "P2P streams" off, torrents aren't
  listed and `Outcome::Peers` says why nothing plays. An add-on that only lists torrents (Torrentio)
  needs it. A torrent never starts by itself for a title the user hasn't chosen one for.
- **Subtitles** come from the file, the stream's add-on and the subtitle add-ons, by the release
  that fits what's playing (`streams::subtitles`). Machine-made ones (the Archive's `.asr.srt`, "AI
  translated") are never offered.
- `player::take_column` sets the player's column handlers after the press is over: Slint panics
  when a callback's handler is replaced while it runs. `core/ui/ways.slint` draws streams and
  subtitles by where they're from, on a title's page and in the player.
- `gather.rs` is what the pages are made of with no window in it: the phone's bridge uses it too.
- `store.rs`: `state/films.json`. A private session keeps nothing. `kept.rs` keeps answers in
  `cache/films` under a hash of their key; streams are never kept on disk.
- Keys: 1–5 the pages, `/`, `r`, `p` play, `T` trailer, `w` To watch, `m` watched.
- Tests: `cargo test --workspace --no-run`, then the `tubcal_films` binary it names; the live ones with
  `--ignored`. Try the room with stand-in add-ons: a debug build with
  `TUBCAL_ADDON_AT=http://127.0.0.1:<port>` asks that address for links to
  `https://stand-in.example/…`. On the phone the address is read from `files/rooms/films/addon-at`.
- The phone's room (`android/rooms/films`): `Films.kt` has the bridge's shapes and the player's
  `Showing`, `Title.kt` the title page and what's under the picture (`Under`), `Pieces.kt` the lists of
  streams and episodes. `tubcal.player.WordsList` is the list of subtitles for every room.

## The desktop app's Read room (`desktop/modules/read/`)

Manga and webtoons (rebuilt 2026-12-30; before it had six publishers' sites of its own). What there is to read
and what's known of it is AniList's; the chapters come from sources the user adds, or their own files.
The header of each file in `src/read/` says what it does; what isn't obvious:
- **Keys.** `anilist:<id>` is a title, and what the desk, the places, Saved and the phone's sync go by.
  `sumi:<tag>-<id>` is a source's book: only a title from the user's own files is opened by it. `tag` stands
  for this device's sources, so a key of another device is never taken for one of this one. A book
  only seen in a list is `sumi:<tag>-new~<source>~<its key>` until `settle` asks for its number.
- **Where a title is read from.** `seek.rs` asks every source for it by its names at once; `fits` says how
  surely a book is the title (8 and more by the same name, 5 to 7 is offered, 0 isn't it) and `sort`
  puts the best first. `store`'s `linked` is the one the user picked. What was found is kept, and asked
  again behind the page when it's old or the sources have changed. A source that answers late is in the menu
  the next time. Novels aren't looked for.
- **What was read** goes by a title and a chapter's number (`store.rs`, `state/read.json`), never by a
  source's chapter, so changing the source keeps it. The sources are never told.
- **The title page**: `title.rs` has its words and their order, for the computer and the phone. `anilist.rs` asks
  the backend; the phone's Kotlin asks through `parts/anilist` with the same shapes.
- **Tubcal ships and suggests no list of sources** (the user's choice: only legal, free ones built in).
  A list warns that others make it (`ui/sources.slint`).
- **The old sites' books** (`store::is_gone`) are looked for on AniList by their names at the
  first start; what isn't there leaves the desk. `read-before.json` is the file as it was.
- **The server.** `desktop/vendor/sumidoku` is a cut-down copy of the user's Sumidoku; `vendor/README.md` says
  what was taken out and how to take over a newer one. Never change `~/Projects/Sumidoku` for Tubcal.
  - `built_in.rs` starts it at the first question (`used()` says whether it ever was) and asks its
    router directly (`oneshot`): no port, no sign-in. `state/sumidoku` has its database and sources,
    `sumidoku` in Tubcal's data the downloads (on the phone in the first), `cache/sumidoku` the covers.
    A lock keeps a second Tubcal out.
  - Its migrations are the original's, all of them: a database that's there has to keep opening.
  - `shops.rs` is its sources: lists, folders, a source's settings (`Knob`) and sign-ins. `remove`
    deletes a source's downloads first: the server would leave the files. On the phone, files you
    pick are copied (`own_folder`) and scanned at once (`own_folder_changed`).
  - It uses the core's SQLite: `vendor/sqlx-sqlite`, and `SQLITE` in `core/build.rs` has the names sqlx asks
    for. `rustls` has two providers in such a build, so the core installs aws-lc before anything connects.
  - Pages come without a size and are measured as they load.
  - Sources, lists, sites and comic files are strangers' (`vendor/README.md` has what holds them). A new request goes
    through `source/web.rs` or `imports/net.rs`, never a client of its own; a new setting's words say `typed=` only when
    the user wrote them; what a source makes the host keep is counted in `held.rs`; and words of theirs go through
    `sumidoku::clean`. A full stack or memory can't be caught: it ends the app.
- Its sources and downloads aren't shared with a linked phone (`share.rs`); the desk and the places are.
- The reader (`ui/reader.slint`) covers the whole window. A turn made while a chapter is still loading is
  ignored (it once marked the chapter read and skipped it). A queued picture of a chapter you've left is
  dropped (`pages::chapter`).
- A `max-width` on something inside a page narrows the whole page: don't.
- Keys: `g r`, 1–5 the pages, `/`, `r`; on a title Space/Enter reads on, `[ ]` the chapters' pages, `s` save,
  `o` AniList; reading: Space, arrows (the book's way), j/k, d/u, `[ ]` chapters, `d` spread, `R` direction,
  `+ -` text, `t` colour, `f` full screen, Esc.
- The phone's room (`android/rooms/read`): `Opening.kt` a title that's open, `Book.kt` its page,
  `Stock.kt` the sources.
- Tests: `cargo test --workspace --no-run`, then the `tubcal_read` and `phone_read` binaries it names.
  `built_in_tests.rs` reads a folder of comics through the whole server, in a process of its own.
- Try it: `TUBCAL_DRIVE` takes `read folder <path>|list <address>|search <words>` (the window that asks for
  a folder can't be driven). Sources to try are the fixtures in Sumidoku's repository
  (`crates/wasm/tests/fixtures`), packed as `.aix` with an `index.json` on a local web server;
  `TUBCAL_ANILIST_AT` points a debug build at a stand-in for AniList.

## The desktop app's Mail room (`desktop/src/mail/`)

Your mail accounts, read and written in the app: Proton Mail (through Proton Mail
Bridge on this computer), Gmail (an app password), Outlook and Hotmail (OAuth), and any
IMAP server. Like News, Films and Read, its backend is Rust inside the app: it talks to
the mail servers itself and never sends mail through the Python server, which is asked
only for remote pictures you let a mail load (`/api/img`).
- `account.rs`: `state/mail/accounts.json` (0600, folder 0700): kind, IMAP and SMTP
  servers (`Security` tls/starttls/none; none only to a server on this computer),
  login, aliases, signature, sent copy, certificate pins. Built-in presets by domain
  (no ISPDB lookups). `secret.rs`: passwords and OAuth tokens apart from it (Windows
  Credential Manager; Linux `secret-tool` when a Secret Service answers, else
  `state/mail/secrets.json` 0600; Settings says which).
- `net.rs`: TCP + rustls with webpki roots. Only a loopback server (Bridge's own
  certificate) may be trusted by its SHA-256 once (`Trouble::Certificate{local}`;
  Settings shows the fingerprint and "Trust this certificate"). `oauth.rs`: Microsoft
  sign-in through the browser, PKCE, answered on `http://localhost:<port>`; the user
  registers an app of their own once (Entra, personal accounts, platform "Mobile and
  desktop" with `http://localhost`) and gives its client ID.
- `store.rs`: `state/mail/mail.db` (SQLite, WAL, a connection per thread; FTS5
  `search`, contentless): messages, bodies kept for Settings' window ("Keep a copy
  of"), folders, contacts (the people you write to, for suggestions), senders (pile
  and pictures choices), snoozes (local only), the outbox, local drafts.
- `work.rs`: per account a look thread (folders every 6 h; syncs `imap::kept` folders:
  role folders, your own folders except Gmail labels and Proton's `Labels/…`, which
  are kept once opened lately), a hands thread (bodies, flags, moves, deletes,
  appends) and a listener (IDLE on the inbox); one outbox thread for all accounts
  (undo-send pause, send later, retries on network trouble, sent copy appended unless
  the provider keeps one; `Event::Answered` marks the answered mail only once sent).
- `parse.rs`: headers, conversations (References/In-Reply-To, else subject), piles by
  the mail's own headers (`pile`: People, Newsletters = List-Id/List-Unsubscribe/bulk,
  Notifications = Auto-Submitted/noreply; no AI), the words through News' `blocks.rs`
  (`from_mail`: remote pictures held as `held` blocks, `cid:` pictures from the mail's
  parts as `mail-part:<row>:<part>`, read by `images.rs` via `mail::picture_bytes`),
  signatures and quoted mail folded, invitations (`.ics`).
- `mod.rs`: the room (three panes; two below 980 px), boxes (inbox of every account
  as one, starred, snoozed, drafts, sent, outbox, archive, spam, bin, your folders),
  search over every folder but spam and the bin, actions with Undo, snooze (choices
  worded by the clock), one-click unsubscribe (RFC 8058 POST through News'
  public-only agent, else a mailto sent for you, else the browser), files (saved with
  the file chooser; ones that can run code are saved, never opened), notices
  (`notify-send`, not while you're in the room). `writer.rs` + `compose.rs`: the
  composer (chips with suggestions, Markdown from the toolbar, Write / Side by side /
  Preview, pictures inline, files, signature and plain-text switches, "attached"
  without a file warns once, drafts kept locally as you type and on the server's
  Drafts on close; a reply nothing was typed into isn't kept). `prefs.rs`: Settings →
  Mail (09).
- `photo.rs` + `retouch.rs` (`ui/photo.slint`, global `Photo`): a picture in the open
  conversation, over the whole window: zoom, the mail's other pictures, Download
  (`~/Downloads`, never over a file), Save as…, another app, and an editor (crop, turn,
  mirror, light, pen, cover) that only ever saves a copy. `photo.rs` is the state, the
  files and the keys (`lib.rs`'s `grab` gives it every key while it's shown);
  `retouch.rs` is pure and tested. An `Edit` is replayed: on a small copy to show
  (`Bench`), on the whole picture to save (`finish`). Frame and marks are in shares, the
  marks of the picture before it's turned. A picture saved unedited is the mail's own
  bytes; a copy keeps the colour profile and drops the EXIF. `images::original(url)` in
  the core gives a picture's file, and `images.rs` turns photos by their EXIF tag.
- UI: `ui/pages/mail.slint`, `ui/pages/compose.slint`, `ui/mail/{data,parts}.slint`,
  the sidebar's MAILBOXES and FOLDERS. Keys: `g m`; j/k, Enter, Esc, c, r, a, f, e,
  #, !, s, U, z, v, x/X, /, 1–3 piles, R, Space, +/−, G; Ctrl+Enter sends.
- Tests: `cargo test --bin tubcal-desktop mail::`. Live: a GreenMail container,
  `docker run -d --rm --name tubcal-mailtest --network host -e GREENMAIL_OPTS='-Dgreenmail.setup.test.all
  -Dgreenmail.hostname=127.0.0.1 -Dgreenmail.users=me:secret@tubcal.test,anna:secret@tubcal.test
  -Dgreenmail.users.login=email' greenmail/standalone:2.1.3` (SMTP 3025, IMAP 3143,
  SMTPS 3465, IMAPS 3993 with a self-signed certificate for the trust flow; no
  STARTTLS, no SPECIAL-USE), an `accounts.json` and `secrets.json` in a scratch
  `XDG_STATE_HOME`, mail seeded with Python's smtplib/imaplib. Never test against a
  real account.

## Tubcal desktop for Windows, macOS and Linux (`desktop/bundle.py`)

Windows, Macs with Apple Silicon and Linux (x86-64) get the desktop app (`desktop/`:
Rust + Slint, a client of the server like the TUI) with a server of its own, each as
a Velopack package that installs in one go and updates itself: `Tubcal-Setup.exe`
(per-user installer), `Tubcal-Mac.pkg` (puts Tubcal.app in Applications) and
`Tubcal-Linux.AppImage` (one file). `.github/workflows/desktop.yml` builds the three
on GitHub's `windows-latest`, `macos-15` and `ubuntu-24.04` and publishes them as one
release. Intel Macs and Linux on ARM aren't built (the user's choice, 2026-12-17).
- **The install folder** (`bundle.py stage --os windows|macos|linux`, default this
  system; every download is pinned by URL and SHA-256 in `PINS`): the app (`Tubcal.exe`
  / `Tubcal` / `tubcal-desktop`), mpv, `backend/` (main.py, the core's, the Screening
  Room's and the Anime's server files per modules.ini, the web pages built with those
  two modules only so Settings → Accounts can link AniList, and a `.env` with
  `TUBCAL_MODULES=youtube,anime`), `python/` (python-build-standalone, the server's
  packages installed by uv for the target platform from uv.lock's hashes; Tcl/Tk,
  tests and on macOS/Linux pip pruned), `bin/` (yt-dlp, a `yt-dlp.conf` that enables
  Node, node, `yt-dlp.version`).
  - mpv: Windows `libmpv-2.dll` (shinchiro's build; `bundle.py mpv` makes `mpv.lib`
    from the DLL's export table). macOS `lib/*.dylib` from media-kit's
    libmpv-darwin-build (mpv 0.36, LGPL, signed; `bundle.py mpv --os macos`). Linux
    `lib/libmpv.so.2` built by `desktop/linux/libmpv.sh` (mpv 0.42 with FFmpeg,
    libplacebo, libass, dav1d and Mbed TLS static inside; only common system
    libraries dynamic, OpenGL only, software decoding). `TUBCAL_MPV_LIB_DIR` tells
    build.rs where to link from; on macOS/Linux it also sets the rpath
    (`@executable_path/lib`, `$ORIGIN/lib`).
  - On macOS/Linux the folder is read-only once installed (inside the .app, a mounted
    AppImage), so `stage` precompiles every `.py` (unchecked-hash `.pyc`) and the
    server runs with `-B`; on macOS it ad-hoc signs any Mach-O file that isn't
    signed (Apple Silicon runs nothing unsigned).
- **Linux build** (`desktop/linux/build.sh`): the app and libmpv in a pinned
  `manylinux_2_28` container (glibc 2.28, so about every distro from 2019 on). libmpv
  takes ~15 min and is kept in `desktop/target/linux/mpv` until libmpv.sh changes; Rust
  and the crates in `desktop/target/linux` too. `bundle.py check` fails a Linux folder
  whose programs need a newer glibc or a library outside `LINUX_SYSTEM_LIBS`.
- **The app runs that server** (`desktop/src/server.rs`): `python -X utf8 -E -s
  main.py` in `backend/` (`-B`, `TUBCAL_AUTO_UPDATE=0` and `TUBCAL_PARENT=<pid>` on
  macOS/Linux), `bin/` first on PATH, data in the app's state folder
  (`TUBCAL_DATA_DIR`). It ends with the app however the app ends: on Windows a job
  object with KILL_ON_JOB_CLOSE, elsewhere main.py's `_exit_with_parent` (stops the
  server once its parent pid changes; `tests/test_exit_with_app.py`). On Linux an
  installed `tubcal` launcher's server comes first (the same data as the web
  interface). yt-dlp updates itself (`-U`) at most daily; on macOS/Linux from a
  writable copy in the state folder (`yt-dlp/`, replaced when a newer one ships).
  - State and cache: Windows `%APPDATA%\Tubcal` and `%LOCALAPPDATA%\Tubcal\cache`;
    macOS `~/Library/Application Support/Tubcal` and `~/Library/Caches/Tubcal`
    (`local.rs`); Linux the XDG folders. Fonts: Segoe UI and Georgia on Windows
    (`win.rs`), Hiragino on macOS (`mac.rs`), Noto CJK if there (else fontconfig's
    fallback) on Linux.
  - Windows only: `CREATE_NO_WINDOW` (its console programs inherit the hidden
    console, so yt-dlp and Node flash nothing; never pythonw); one Tubcal per user (a
    named mutex; a second launch brings the first window forward); the C runtime is
    static (`desktop/.cargo/config.toml`).
  - Linux AppImage only (`appimage.rs`): the first start writes
    `~/.local/share/applications/tubcal-appimage.desktop` + its icon, pointing at
    `$APPIMAGE`, and rewrites it when the file moves; one the user deleted stays
    deleted (local key `menu_entry`).
  - macOS mail notices go through `osascript` (`mail/mod.rs`).
- **Updates** (`desktop/src/update.rs`; the `velopack` crate is pinned to the
  workflow's `VPK_VERSION`): `VelopackApp::run()` comes first in `main` (install hooks,
  and a downloaded update not yet applied). 30 s after the server answers and every
  6 h, `GithubSource` reads the ten newest releases for this channel's feed
  (`releases.win.json`, `releases.osx-arm64.json`, `releases.linux-x64.json`),
  downloads a newer package and offers "Restart now"; otherwise it goes in silently
  when the app closes (`wait_exit_then_apply_updates`). On Linux that replaces the
  AppImage file where it is. `TUBCAL_UPDATES=0` turns it off; `TUBCAL_UPDATE_FEED=
  <folder>` reads a folder of packed releases instead of GitHub. A copy not installed
  from a release (`update::installed()`) never looks, and Settings hides the switch.
  It is the app's only direct internet traffic apart from News, Films, Read and Mail.
- **Releasing:** raise `version` in `desktop/Cargo.toml`, commit and push, then
  `desktop/release.sh` (checks, tags `desktop-v<version>`, pushes the tag). The
  workflow checks the tag against Cargo.toml, builds the three, runs `bundle.py check`
  on each (starts the staged server, wants exactly youtube+anime, tries one real
  yt-dlp resolve, which only warns; on Linux/macOS also the libraries), on Windows
  `tests/test_peers_windows.py`, on Linux `desktop/linux/smoke.sh` (the AppImage under
  Xvfb: server, menu entry, the server going with the app), then `vpk pack` (after
  `vpk download github --channel …`, for a delta). Once all three built, one `gh
  release create --latest=false`: "latest" is the phone's (install.sh --phone reads
  releases/latest). Assets: the three installers, the three feeds, the full and delta
  nupkgs (Windows `Tubcal-<v>-full.nupkg`, the others `Tubcal-<v>-<channel>-full.nupkg`).
  A push to a `desktop-ci/<anything>` branch builds and checks without publishing (the
  run's artifacts). Nothing is signed: SmartScreen asks once on Windows, and the Mac's
  .pkg needs System Settings → Privacy & Security → Open Anyway. The Mac needs macOS
  13.5+ (Node 26's minimum).
- `server/peers.py` checks the account on Windows too: GetExtendedTcpTable gives the
  client's PID, its token the SID; a process this account may not open is another
  account's; a table without our own end is UNKNOWN (not checked). On macOS nothing
  asks the kernel yet, so every connection is UNKNOWN (not checked).
- Trying it from Linux:
  - Linux: `desktop/linux/build.sh`, a web build made by `TUBCAL_MODULES=youtube,anime
    npx vite build --outDir <tmp>` (never over frontend/dist, which the running server
    serves), `bundle.py stage` + `check`, then `vpk pack` (a .NET SDK and
    squashfs-tools; an Ubuntu container does) and `desktop/linux/smoke.sh <AppImage>`.
    `desktop/linux/distros.sh <AppImage>` runs the smoke test on AlmaLinux 8, Debian
    12, Ubuntu 22.04/24.04, Fedora, openSUSE Leap and Arch. Updates: pack two
    versions and run the older with `TUBCAL_UPDATE_FEED=<the newer's folder>`.
  - Windows: `bundle.py mpv desktop/target/windows-mpv --os windows`, then
    `TUBCAL_MPV_LIB_DIR=… cargo xwin build --release --target x86_64-pc-windows-msvc`
    in `desktop/`, then `bundle.py stage --os windows`. `check` and `vpk` need Windows.
  - macOS: `bundle.py stage --os macos` with any file as `--exe` checks the downloads
    and packages; building, `check` and `vpk` need a Mac (or the workflow).

## Commands

```bash
# one-time / after dependency changes
uv sync                                   # backend deps (Python >= 3.12) + the Anime's group
uv sync --extra brain                     # + The Archive (faster-whisper, numpy)
uv sync --extra editor                    # + Composing Room terminal/LSP (flask-sock)
cd frontend && npm install                # frontend deps

# run — single-port production mode (Flask serves frontend/dist)
cd frontend && npm run build && cd ..
uv run python main.py                     # http://127.0.0.1:5000

# run — dev mode (two servers, /api proxied 5173 -> 5000)
uv run python main.py                     # backend on :5000
cd frontend && npm run dev                # UI on :5173

# tests
uv run pytest                             # all backend tests
uv run pytest tests/test_api.py::test_name -q   # a single test
```

There is no linter/formatter configured, and no frontend tests. After a UI change
in production mode you must `npm run build` and hard-refresh; backend changes need
a server restart.

## Architecture

**Request flow:** React (`frontend/src/api/client.js` → `api()`/`useApi()`) →
Flask blueprints in `server/api/*` → source adapters in `server/sources/*` →
`server/httpc.py` (shared `requests.Session`) → external platform. Every API
response is wrapped `{ok, data}` / `{ok, error}` by `server/api/__init__.py`'s
`ok()`/`err()` helpers, and the client unwraps `data` or throws on `ok === false`.
`/api/*` responses are forced `Cache-Control: no-store`; everything else is the SPA.

**Entrypoint (`main.py`):** `updater.check_and_update()` (with the Anime) →
`db.init_db()` → `db.note_modules()` → `create_app()` → with the Screening Room, warm
the "picked for you" cache, backfill channel avatars and start the notifier →
`brain.start()` (the Archive's worker and the Edition's press, each if installed) →
`app.run()`. Werkzeug's access log is filtered (`main._QuietAccessLog`): requests that
worked aren't logged and failures lose their query strings; `TUBCAL_ACCESS_LOG=1`
keeps everything.
Background warming exists so slow shelves are ready before first request.
`server/updater.py` upgrades `anipy-api` in place from PyPI on startup (allanime
rotates its site crypto and the fix ships as a release); it must run *before*
anything imports anipy, is best-effort/offline-safe, and honors
`TUBCAL_AUTO_UPDATE=0`. `server/notifier.py` polls upcoming subscribed streams and
fires a `notify-send` desktop ping ~10 min before one goes live (no-op if
`notify-send` is absent). Inside the `quiet_hours` setting (`[from, to]`, wrapping past
midnight; Settings → Playback → Night) it keeps quiet and lets that stream go.

**Caching (`server/cache.py`) is central.** Two layers (a bounded in-memory LRU,
`CACHE_MEM_MAX` entries, in front of a `cache` table in SQLite) so caches survive
restarts and a long-running server doesn't grow. Key functions: `cached(key, ttl,
fetcher)`, `cached_swr(...)` (stale-while-revalidate), `warm(...)`, `invalidate(prefix)`, and
`expire(prefix)`, which marks entries out of date but keeps them as the fallback
(`/refresh?keep=1`).
Expired rows are kept deliberately: if an upstream fetch fails, the stale payload is
served instead of erroring — this is what keeps Reddit's aggressive rate limiting from
breaking the app. TTLs live in `server/config.py`. When adding a source call, wrap it
in the cache with an appropriate TTL rather than fetching raw. Rows a week past
their fetch are pruned by `db.prune_old_data`, at startup and then daily from
`server/housekeeping.py` (wall-clock, so a suspended laptop still comes due).

**Rate limiting:** `server/httpc.py` enforces per-host minimum spacing via
`config.HOST_INTERVALS` (Reddit is throttled to one request / 3s). It also runs a
deliberately large connection pool because proxying an HLS rendition fans out into
many concurrent segment fetches to one googlevideo host.

**State & persistence:** everything lives in one SQLite file `data/tubcal.db`
(git-ignored) via `server/db.py` — subscriptions, settings (key/value), watch
history + playback progress, saved items, OAuth credentials/tokens, and all Archive
data (transcripts, chunk vectors as float32 blobs, queue/status). All DB access goes
through the functions in `db.py`; there is no ORM. `server/snapshots.py` copies the
file once a day (from `housekeeping`) to `data/snapshots/tubcal-YYYY-MM-DD.db`: SQLite's
online backup API, the cache table emptied and vacuumed out, folder 0700 and files
0600 (they hold the same tokens), the newest `snapshots_keep` kept (0 = off).
`restore(name)` snapshots the present first ("before-restore"), backs the chosen file
up over the live one while the server runs, then re-runs `init_db` and drops the cache.
Settings → Your data (`GET /api/data`, `POST /api/data/snapshot|restore`) shows the
file, what it holds and the snapshots. `android/tools/sync-data.sh` still leaves its
own `<db>.bak-<stamp>` copies beside the DB. Tests: `tests/test_snapshots.py`.

**Sources (`server/sources/`)** each own one platform's quirks:
- `youtube.py` — RSS for subscriptions (no API key needed), `innertube.py` for
  search, `invidious.py` for trending (and as the search fallback), `yt-dlp` (must
  be on PATH) for stream resolution and captions.
  `get_discover()` builds "The Projection" recommendation shelf from watch history.
  `youtube.search()` owns the search routing: `innertube.py` talks to YouTube's own
  `youtubei/v1/search` with the WEB client context — one unauthenticated POST,
  sub-second, no key and no middleman — and Invidious sits behind it only as a
  fallback, since its public instances now answer search with 401/403/429 far more
  often than with results. Pagination is by continuation token (the response's
  single `continuationItemRenderer`), passed back through `?continuation=`;
  `?page=N` is still carried so the token-less Invidious fallback can keep
  numbering. A *genuinely* empty result is distinguished from an unreadable
  response (`twoColumnSearchResultsRenderer` present = a real results page) so an
  ordinary no-match query returns `[]` fast instead of grinding through every dead
  instance to report the same emptiness — that cascade was the "signal lost —
  All Invidious instances failed" error. Thin result sets are topped up by
  `_fuzzy_augment` from cached subscription feeds. Tests: `tests/test_search.py`.
  `youtube.related` (`GET /api/youtube/related/<id>?continuation=`, the desktop
  player's Up next) reads the same API's `youtubei/v1/next`: the watch page's
  column of `lockupViewModel`s (`innertube._lockup`; views from the spoken
  "23 million views" label, ages only as "9 years ago"), ~20 a slice by
  continuation, cached `TTL_YT_RELATED`; Invidious's `recommendedVideos` for the
  first slice when it can't be read. Tests: `tests/test_related.py`.
  Quality ladder: YouTube's default player clients now expose at most one muxed
  rendition (progressive itag 18 / 360p) — every higher resolution ships only as
  *adaptive* DASH (separate avc1 video-only + AAC audio). So `_collect_streams`
  keeps 360p as an instant floor and, for each avc1 height above it, emits an
  `adaptive` HLS entry pointing at a *synthesized* master playlist. `server/sources/fmp4.py`
  parses each rendition's `sidx` into byte-range segments and `server/api/youtube.py`
  serves a master (one video variant + the original audio as an alternate group)
  plus per-track `#EXT-X-BYTERANGE` media playlists; hls.js muxes video+audio in
  the browser, fetching straight from googlevideo through the existing segment
  proxy — no ffmpeg, no account, no third party, native seeking. `_pick_audio`
  keeps only the creator's original track (dubs/DRC dropped). A resolve that
  yields only the 360p floor is cached briefly (self-heals on the next open).
  Live broadcasts have no DASH, so they stay on YouTube's own HLS: muxed rungs as
  they are, and the demuxed kind (video-only rungs + an audio-only playlist, most
  broadcasts since late 2026) paired by `_collect_live_streams` into a master whose
  `v.m3u8`/`a.m3u8` are YouTube's live playlists rewritten through the proxy
  (`_live_master`/`_live_media`; tests/test_youtube_live.py).
  **Playback resilience.** A googlevideo URL is IP-bound and expires, and the
  playlist freezes it in at open time. So:
  - Adaptive segment proxy URLs carry `&v=<video_id>`. When googlevideo refuses
    one (403/404/410), `api/youtube._fresh_url` re-resolves the video, at most once per
    ~20s, and takes the same itag (same file, so the byte range still lines up).
    `_FRESH` remembers the swap for later segments.
  - `httpc.stream_get` retries drops, timeouts and 5xx/429.
  - `server/api/relay.py` resumes a body that breaks mid-way from the exact byte
    it reached, so the player never sees a truncated segment. The anime proxy uses
    the same retries and resume.
  - On the client, `lib/hlsPlayback.js` (shared with the phone app):
    - patient load policies and a deeper buffer;
    - a fatal-error recovery budget per minute rather than per video;
    - a stall watchdog that restarts a stopped loader;
    - a position-preserving rebuild.
    It reports `onGiveUp` only after rebuilds fail. A "Reconnecting…" hint shows
    only while playback is actually stuck, and `onPlaying` clears any stale
    error. Tests: `tests/test_media_relay.py`.
- `reddit.py` — anonymous access is RSS-only (Reddit blocks anonymous JSON), so
  logged-out data is degraded; OAuth upgrades it. Threaded comments.
- `hackernews.py` — Firebase API + Algolia search. It is the reference pattern for
  a source adapter: `normalize(item)` / `get_feed()` / `search()` / `get_item()`,
  each wrapped in `cache.cached()`.
- `github.py` — GitHub, through two front doors:
  - The REST API: 60 requests/hr/IP without a token, 5,000 with one, counted per
    bucket (core, search, graphql, code_search). `_api` keeps those books from the
    response headers (`budget()`, shown as the room's gauge), fails fast while a
    bucket is empty, and raises `GitHubError(message, status, kind)` with a
    sentence fit to show. `_cached` revalidates with the stored ETag (a 304 is
    free with a token). API calls go through `httpc.get(..., host_limits=False)`
    / `httpc.request` (GitHub's reset header is an epoch, not seconds), always
    `anonymous=True`.
  - github.com itself, which costs no budget: `/trending` (+ `/developers`,
    `parse_trending` reads the stars gained; falls back to a created-recently
    search), `/users/<login>/contributions` (`parse_contributions`), and each
    repo's `commits.atom` / `releases.atom` (`parse_atom`).
  - GitHub trimmed its Events API in 2025: a PushEvent has no commits and a
    PullRequestEvent no title. So a followed *repo*'s feed is the two Atom feeds
    plus one issues call (issues + PRs with titles); only a followed *person*
    still reads events (`_event_text` copes with both payload shapes).
  - Ids: repos are `github:repo:<owner/name lowercased>` and releases
    `github:release:<repo>@<tag>`, so the same thing saved from trending, Atom
    or the API is one saved entry. Issues/PRs `github:issue|pull:<repo>#<n>`,
    commits `github:commit:<repo>@<sha>`, people `github:user:<login>`.
  - The account: a token in the `oauth` table, provider "github"
    (`db.set_oauth_token`), linked by taking the GitHub CLI's sign-in
    (`gh auth token`) or by pasting a PAT (`link_token` checks it against
    `/user`). The legacy `github_token` setting / `TUBCAL_GITHUB_TOKEN` still
    count. `account()` reports login + `capabilities(scopes)`: notifications need
    `notifications` or `repo` (never a fine-grained token), star/comment
    `public_repo`/`repo`, following `user:follow`. The token never reaches the
    page. Account-only calls (`notifications`, `work` = four `@me` searches,
    `stars`, `received`, star/follow/comment) cache under `github:my:<login>:`.
  - API: `server/api/github.py` (`/api/github/*`); `/feed/github` stays in
    its own blueprint in `api/github.py` (`github_feed_bp`). Tests:
    `tests/test_github.py`, `tests/test_github_normalize.py`.
- `github_local.py` — the GitHub checkouts in `EDITOR_ROOT` (one or two levels
  down): branch, changed files, ahead/behind from `git status --porcelain -b`
  (with `GIT_OPTIONAL_LOCKS=0`), and with a token whether upstream moved since
  the last fetch. `start_clone` runs `git clone --filter=blob:none` in a thread
  (progress parsed from git's stderr; private repos over ssh); `fetch` runs
  `git fetch --prune` (never touches the working tree). Without git (the phone)
  `available()` is False and the room hides it.
- `anilist.py` — GraphQL; reads cached, user writes (progress sync) uncached.
  AniList now 403s *unauthenticated* reads, so `_post` falls back to the connected
  account's OAuth token when a caller passes none. `media()` carries the cast
  (characters + every dub's voice actors, so the client owns the language switch);
  `staff()` backs the voice-actor dossier at `/anime/voice/:id`. Names come from
  `userPreferred`, which honours the account's own name-order setting — it can read
  "Luffy D. Monkey", and there is no fixing it here, since AniList stores the given
  name in `first` for Japanese and Western characters alike. The native name is
  rendered alongside because it carries the true order. `discover()` filters the
  browse wall by any mix of genres + tags (AniList ANDs `genre_in`/`tag_in`), a sort
  dial and an optional text query, forcing `isAdult:false`; `genre_collection()`
  serves the picker's genre roster + tag vocabulary (grouped by category, adult tags
  dropped, cached a day). Both back the Browse tab's genre/tag finder — and the
  detail page's genre/tag chips deep-link into it via `?tab=browse&g=`/`&t=`.
  `search`/`browse`/`discover` are paginated: each returns `{items, has_next}` (from
  AniList `pageInfo.hasNextPage`) so the Browse wall can infinite-scroll, and each
  caches via `cache.cached_dynamic` with a short `TTL_ANILIST_EMPTY` on an *empty*
  page so a transient rate-limit can't strand a shelf blank for the full window.
  With tags chosen, every discover item carries `tag_match` (each chosen tag's rank,
  the weakest = `min`, the mean) and the client shows it under the card. Sort `match`
  (Best tag match, offered only with tags) isn't an AniList sort, and AniList's page
  totals are fake (always 5000): `discover_by_match` collects titles with
  `gather_matches` (one page at your Tag % floor `min_tag_rank`; a bigger set
  walks the `minimumTagRank` bands 90/75/60 down to your floor, each band whole,
  ≤ `MATCH_REQUESTS` calls of 50, stopping early when `_budget()` is low), sorts by
  `match_order`, caches the whole list in one row and serves pages from it. Its
  `match` says down to which % it's complete (`floor`; below, only the best-known),
  which the end of the shelf explains. Also `popularity_min` (on N+ lists) and sort
  `favourites`. Tests: `tests/test_anilist.py`.
  **Rate budget:** AniList currently allows 30 requests/min (not the documented 90).
  `_post` records `X-RateLimit-Remaining` and, on a 429, starts a cooldown during
  which calls fail fast (so stale cache is served at once); the fan-out walkers
  (`relations_batch`, the schedule/season page loops) check `_budget()` between
  batches and stop early, returning partial results. `relations_batch` caches each
  title's relation edges on its own key via `cache.cached_many` (12h) and fetches
  misses `id_in` 25 at a time — the sequel radar (`sequel_radar`/`find_sequels`) and
  the watch-order guide (`franchise`/`build_franchise`, main line = largest
  SEQUEL/PREQUEL cluster of TV/ONA/movies) both walk it. Other pure, unit-tested
  pieces: `build_media_filter` (every finder filter → GraphQL; enums validated since
  one bad enum fails the whole query), `compute_stats` (the Ledger, computed from the
  list itself because AniList's own statistics come back empty for some accounts),
  `compare_lists` (affinity = Pearson of shared scores), `norm_notification`,
  `validate_review`. Detail-page extras (rankings, stats, staff, trends, reviews,
  links, schedule) are a *second* request (`media_extras`) to stay under AniList's
  query-complexity limit. Field names were verified against a live introspection
  dump; re-introspect rather than guess when adding a query. Tests: `tests/test_anilist.py`.
- `anime_source.py` — resolves the episode list + playable streams. Its sources,
  in order: **`hianime.py`** (hianime.at + its ZokoAnime embed — what ani-cli 5.1
  moved to), then `anipy_api` (allanime/animekai — allanime answers
  `AA_CRYPTO_STALE` and anipy 3.10 dropped it from its registry, so this only
  helps if a later release revives it), then `weeb_fallback`. hianime's embed is
  addressed by **MAL id + episode** (`zokoanime.video/stream/mal/<mal>/<ep>/<sub|dub>`),
  which AniList carries, so the episode list is numbered from AniList's aired count
  after one probe, and playback needs no title search; titles without a MAL id walk
  hianime the way ani-cli does (search → episode list → servers → the ZokoAnime
  `data-hash`). The embed's `window.__P` is base64 JSON XOR-ed with
  `otaku-embed-v1`; it holds the HLS master, every subtitle track and intro/outro
  timings (→ `skip`). Segments are plain MPEG-TS; the subtitle host wants the
  embed origin as Referer (`/api/anime/sub?r=`). `watch()` returns
  `{sources,subtitles,headers,skip,audio,audio_options}`; old allanime-era keys are
  re-addressed through the AniList id's MAL id. Every source's failure is
  collected into the error, which the player shows. The old `TUBCAL_ANIME_SOURCE` /
  `anime_source_url` setting is inert. Tests: `tests/test_hianime.py`.
  Auto-watched: the anime player reports progress under item ids
  `anime:<anilist_id>:<episode>`, so `feeds.post_progress` piggybacks on those
  POSTs and, once past `ANIME_WATCHED_PERCENT` (default 80), advances AniList
  progress via `anilist.mark_episode_watched` (advance-only, in a background
  thread, once per episode per run) — no extra client call.
- `animethemes.py` — a title's openings/endings from AnimeThemes, looked up by
  AniList id (one filtered request, no key), served at `/api/anime/themes/<id>`
  and cached a day (an empty answer 6h: an airing show's OP often lands days late).
  The title page's `components/anime/ThemePlayer.jsx` plays the opening covering
  your next episode straight from AnimeThemes' audio CDN. Spans overlap in their
  data (OP1 "1-" after OP2 took over at 14), so the latest-starting cover wins.
  Settings `anime_theme_audio` / `_volume` / `_seconds` gate the autoplay; it
  fades out when a video opens or comes to the front, the tab hides, or the page
  unmounts. The chip stays as a manual player either way.
  Tests: `tests/test_animethemes.py`.
- `weeb_fallback.py` — second anime scraper (weeb-cli's `aniworld` provider,
  EngSub/EngDub HLS). `anime_source.watch()` falls back to it when anipy/allanime
  can't resolve, and it returns the identical `{sources,subtitles,headers}` shape
  so nothing downstream special-cases it. Two independent sites rarely break the
  same day — that redundancy is the whole point. Imports are lazy and guarded; the
  provider class is instantiated directly rather than via weeb-cli's registry,
  whose `pkgutil` discovery finds nothing under Chaquopy on the Android build.
- `dev.py` — The Workbench (Coding channel, route `/dev`): one programming language per
  "service manual". `LANGUAGES` is a pure-curation registry (facts, docs, podcast
  RSS dials, core-team blog feeds, GitHub repo, per-language accent) — adding a
  language is adding one dict, no new endpoints or UI. Shelves are one endpoint
  each under `/api/dev/<lang>/…` (videos via `invidious.search`, podcasts + blog
  updates via a namespace-agnostic RSS/Atom parser (`parse_feed`), trending repos
  via `github.trending(language=…)`), so each loads and fails independently. The
  "current stable" stamp is best-effort: GitHub `releases/latest`, falling back to
  a per-language `tag_re` over `/tags` (CPython finals only) or Go's own
  `go.dev/dl/?mode=json` — golang/go's tag listing is lexicographic garbage.
  Podcast episodes play on the bench radio (below); videos open in the normal
  in-app player since Invidious items are already yt-shaped. Tests:
  `tests/test_dev.py` (network edge monkeypatched).
- `fuzzy.py` — rapidfuzz scoring over recently cached feed items, used as a
  fallback when a platform's own search returns little or nothing, so a near-miss
  query still lands without another API hit.
- `mixer.py` — deterministic weighted round-robin that interleaves platforms into
  the Front Page "For You" feed.

**The Edition (`server/brain/{cluster,feed_index,edition}.py` + `server/api/edition.py`)**
is the daily synthesized paper (Social channel, route `/edition`). Architecture rule:
the request path computes nothing — a background thread (started in `main.py` via
`brain.edition.start()`) builds one JSON payload per day into the `editions` table,
and `GET /api/edition/latest` is a single row read. `cluster.py` is pure functions
(canonical-URL hard-linking, greedy centroid clustering over unit vectors so cosine
= dot, salience, layout) — extend it there and keep it I/O-free; it has the deepest
test coverage (`tests/test_edition.py`). LLM synthesis is capped (≤6 calls/build),
time-boxed, and gated by `_validate_synthesis` with a template fallback — never let
unvalidated model output into a payload. The **lede alone** gets a transcript block:
if its top-ranked item is already transcribed in The Archive, `_transcript_block`
attaches that video's stored TL;DR plus the `EDITION_TRANSCRIPT_CHUNKS` parts most
relevant to the headline (`search.rank_doc_chunks` — doc-scoped cosine, returned in
transcript order), capped at `EDITION_TRANSCRIPT_CHARS`, so the copy desk writes from
what was *said* rather than from a title and whatever description the platform
published. Falls back to the transcript's opening when the doc has no usable vectors,
and to no block at all otherwise; it never raises, and it costs one embed call, not an
extra chat call. Columns deliberately stay on the cheap prompt. The story records
`transcript_of` (the item id read in full, or null). Degrades: no numpy/Ollama → "wire" edition
(URL hard-links only) → embed model adds semantic clusters → chat model adds prose.
Settings → The Edition reads `GET /edition/press` (`edition.press()`, one Ollama call): the
writer in effect (`edition_llm_model`, else `brain_llm_model`), whether it's pulled
(`llm.pulled`: exact name among chat models, the build's own test), a pulled one to offer
in one press (it sets whichever of the two settings the paper follows), and the topic
model. Never the Archive's `/brain/status`: an install without the Archive has none.

**The Archive (`server/brain/`)** is optional and fully local. A background `worker`
transcribes watched videos with faster-whisper (`transcribe.py`), chunks + embeds
transcripts into SQLite (`search.py` does brute-force cosine over `brain_all_vectors()`),
and answers via a local Ollama server over plain HTTP (`llm.py`, no client lib). It has
knowledge memory (the transcript corpus), not conversational memory — each answer is
fresh. Requires the `brain` extra and a running Ollama server; degrades gracefully when
absent.

`summarize.ask()` is two-stage, because a retrieved chunk is a ~45s keyhole and the
sentence that answers the question is often just past its edge. Stage 1 hands the
model the numbered excerpts and asks (JSON-only, `temperature=0`) which
`BRAIN_ASK_EXPAND` (default 3, `0` disables) are worth a closer read; stage 2 re-renders
those with `BRAIN_ASK_EXPAND_RADIUS` chunks either side attached
(`db.brain_chunk_window`) and asks for the answer. So it is two LLM calls per question,
both local. Anything malformed from stage 1 — bad JSON, wrong types, out-of-range
indices, an unreachable Ollama — falls back to the top-scoring excerpts rather than
failing the ask; validate model output, never trust it (same rule as The Edition).
Each excerpt carries its provenance: title, **channel**, timestamp span, position in
the video (`part n/total`), video length, watch date, rewatch count, transcript
language, retrieval score, and — once per video, on its first excerpt — that video's
stored TL;DR. Those come from `db.brain_context()`, a small keyed-by-item_id lookup
kept deliberately *out* of `brain_all_vectors()`, which scans the whole corpus on every
query and must stay narrow. Windows are deduped against every other excerpt's chunks so
no passage is ever sent twice. The response's `expanded` list marks which citations got
the deep read; the UI rings those chips. Tests: `tests/test_brain_ask.py`.

**The Composing Room (`server/api/editor.py` + `server/editor/` + `frontend/src/components/editor/`)**
is the code editor room (Coding channel, route `/editor`): CodeMirror 6 with real modal vim
(`@replit/codemirror-vim`), file tree, tabs/splits, go-to-file, project grep (rg with
an os.walk fallback), git gutter/branch, a which-key leader menu, session restore
(`editor_state` table), an integrated PTY terminal, and an optional LSP bridge.
Security rule: every client path goes through `_safe()` in `server/api/editor.py`,
which resolves against `config.EDITOR_ROOT` (env `TUBCAL_EDITOR_ROOT`, default
`~/Projects`) and rejects escapes — traversal, absolute paths, and symlinks out.
Writes are atomic (temp + `os.replace`) with an mtime precondition (409 on conflict;
`:w!` forces). The terminal (`server/editor/terminal.py`) and LSP bridge
(`server/editor/lsp.py`, stdio JSON-RPC ⇄ plain-JSON WebSocket frames) ride on
`flask-sock` (`editor` extra) and degrade to a pure editor when absent; language
servers are probed at launch (`lsp.available()` — `which` alone lies for rustup
shims). The CM theme (`components/editor/cm/theme.js`) uses only `var(--token)`
references so all skins restyle the buffer with zero JS; xterm's ANSI palette is
rebuilt from tokens on `data-theme` mutation. While the room holds focus it sets
`document.body.dataset.editorFocused` so the global vim nav stands down. Tests:
`tests/test_editor.py` (containment is the part to keep green).

**Frontend (`frontend/src/`):** React 19 + Vite, React Router. `state.jsx` holds all
shared state as a stack of context providers (`useSettings`, `useSubscriptions`,
`usePlayer`, `useProgress`, `useSaved`, `useAnimeSync`) wrapped by `AppProviders`.
One page component per "room" in `pages/` (Edition, ScreeningRoom, Dispatch, Wire,
Archive, Composer, Github, Workbench, plus SavedPage and SettingsPage), all
lazy-loaded and routed in `App.jsx` under their channel's layout route
(`SocialLayout`, `CodingLayout`, `VideoLayout` — each a frame from
`components/channels/` around its own Suspense; the Anime's routes nest inside
`VideoLayout` under `AnimeSection`, and Saved/Settings sit under `DeskLayout`) — keep
the route, the `pages/` component, and the `lib/rooms.js` entry in sync. No frame has
a tall masthead, so every room's page starts near the top of the screen. The Video
console and the Coding activity bar hang in the shell's left margin on wide screens.
Skins restyle the frames through the
`.tc-console`/`.tc-bar`/`.tc-nav`/`.tc-navitem(-on)`/`.tc-navno`/`.tc-topline`/`.tc-wordmark`
hooks (see the head of `styles/themes.css`). `Home` (eager) is `/`. CSS Modules per page/component, design tokens in `styles/tokens.css`
and `styles/themes.css`. Skins are a registry in `lib/themes.js` (`dark`, `light`,
`terminal`, `bauhaus`, `blueprint`, `aqua`, `space`, `bench`) — each is a `[data-theme]`
block overriding tokens, so component CSS restyles for free via `var(--token)`;
the saved theme is injected server-side into `index.html` on first paint. Note
`dark`/`light` are not the only two: `bauhaus` and `aqua` are light-backed as well
(`--ink` is the background), which matters for anything reading `color-scheme`.
`bench` ("Cutting Mat") is drawn from the user's own desktop. It shows Catppuccin
Macchiato windows over a teal cutting-mat backdrop, uses the system's JetBrains
Mono, and draws the current room as a lualine block. It is `desktopOnly`, so the
phone's pickers skip it (`skinsFor(phone)`). It works through a few global hooks
that only it styles:
- `.tc-main`: a page's area, which becomes a window.
- `.tc-console` and `.tc-bar`: the channels' consoles and bars (the active room is
  the lualine block).
- `.tc-strip` and `.tc-hero`: Home's lines (date, summary, hints) and greeting.
- `.tc-float`: toasts and the Saved & Settings drawer.

Anything that can land on the bare mat needs a dark backing in that skin. A room's view state (active tab,
filters, search) belongs in the query string, not `useState` — opening a detail
route unmounts the room, so local state is lost on back. `useParamState` in
`lib/urlState.js` (re-exported by `components/anime/shared.jsx`) is the reference: it writes with `replace` (a filter toggle is
not a destination) and drops default values from the URL. It builds every write on
`latestParams()` (the live `window.location`), because React Router's functional
`setSearchParams` gets the *render's* params — two writes in one handler would
otherwise clobber each other; any hand-rolled `setSearchParams` should do the same. The video player (`components/player/`)
uses `hls.js`. Full keyboard nav + command palette in `components/layout/`.

The player (`PlayerLayer.jsx`) keeps one `<video>` per open video and only restyles
the card between expanded and docked, so playback never restarts. Expanded is a
theatre: a dark backdrop with the thumbnail blurred into an ambient glow, the picture
sized to the largest 16:9 that fits with `WatchInfo.jsx` under it (title, channel face
+ subscribers + `SubscribeButton`, Save / copy-link-at-this-second / YouTube, the
window buttons), and `NotesPanel.jsx` beside it (a sheet over it under 1100px):
About (stats, the description through `richText.jsx`, tags, the up-next queue),
Chapters, Comments (`VideoComments.jsx`), and the Archive's Transcript (follows the
playhead) and Summary. `richText.jsx` makes descriptions and comments live without
ever injecting HTML — Invidious comment HTML is walked with an allow-list: a
timestamp seeks, a link to another video opens it in the player (details fetched
first via `watchLinks.js`), a hashtag or channel opens it in the Screening Room.
Video metadata comes from `youtube.video_meta` (pure, tested): chapters, the
"most replayed" heatmap (normalised 0–1 per slice, drawn as a ridge over the seek
bar in `PlayerControls.jsx`, which also cuts the bar at chapter breaks), subscriber
count, comment count, tags. The card and the notes share that one request through
`lib/useShared.js`. Comments are `/youtube/comments/<id>?sort=top|new&continuation=`
(`{comments, continuation, count}`); each carries the author's face and channel id
and the creator/verified/member/hearted/edited marks. Keys while expanded: Space/K,
J/L, arrows, 0–9, M/F/C, `<`/`>` speed, Ctrl+←/→ chapters, Shift+N next, `Z` sleep
timer, `?` help, Esc to the corner. The browser's Back minimizes too
(`useBackMinimizes.js`: one marked history entry while expanded; links in the
player navigate with `fromPlayer()`, which replaces it). The sleep timer (`lib/sleepTimer.js`, a moon in the
controls) is one store for the whole station, so it outlives the video it was set on:
"end of this video/episode" stops there (no Up next, no next-episode countdown, via
`ended(id, {advance:false})`), or after N minutes the player you can hear fades out
over 12s so it is silent on time, every player pauses, the picture stays dimmed until
something plays, and your volume is put back for next time. Any media element joins it
through `useSleepFade(ref, {audible, onDoze})`; the bench radio does, from its host (a
moon dial on the radio steps the same timer).

**The bench radio** (the Workbench's podcasts, and saved episodes) is one for the
whole station, so an episode plays on in whatever room you go to:
- `lib/radio.js` is the store: `tune` (plays, from the episode's kept place) /
  `toggle` / `seek` / `switchOff`; places in localStorage `tubcal.radio`, so a
  half-heard episode resumes and the Workbench list says "46:10 left".
- `components/radio/RadioHost.jsx`, mounted once in `App.jsx`, owns the one
  `<audio>`, the sleep fade, MediaSession, and one sound at a time (a video turning
  audible pauses the radio, the radio starting pauses the rest).
- `RadioChip` shows it while it's on: in each frame's bar (just the button beside the
  Social bar's sections and on narrow screens), the Video console's foot, and Home's
  speaker grille.
- On the phone the Workbench hosts it itself, so leaving the page ends it.

**Settings** (`pages/SettingsPage.jsx`) is an index plus one open section:
- `pages/settingsSections.js` lists the sections, their groups and the words
  "Find a setting" matches. Each index entry shows the section's current state.
- `?s=<id>` opens a section and pushes history.
- Below 820px (the phone) the index is the page and each section opens as its
  own page. The phone build's `__TUBCAL_APP__.phone` drops desktop-only sections
  (the Composing Room).
- Every setting is a `Row` (label + hint left, control right) inside a `Group`:
  `Switch` for on/off, `Choice` for named options.

**Subtitles** are drawn by Tubcal, not the browser:
- `components/player/Subtitles.jsx` has `SubtitleOverlay`. It sets the chosen
  `<track>` to `hidden`, so the browser still parses the WebVTT and updates
  `activeCues`, then draws the active cues over the picture.
- The look is one `subtitle_style` setting: `lib/subtitleStyle.js` holds the shape
  and limits; `server/api/settings.py`'s `subtitle_style()` validates, clamps and
  stamps `updated_at`.
- `useSubtitleStyle` shares an edit in progress with every player and editor, and
  saves after a pause.
- `pickTrack` chooses the first track from the preferred language and on/off choice.
- `SubtitleStyleEditor` appears in the player's Subtitles menu and in Settings, and
  the phone app uses the same pieces.
- Never put `default` on a `<track>`; the overlay owns the tracks' modes.

An **anime episode** gets its own player, built from `components/player/anime/`:
- Accent: the card's `--signal` is set to the show's colour (`showAccent`), so the
  scrubber and cues retheme with no forked CSS.
- `AnimeStrip` replaces `WatchInfo`. It shows the show, the episode number and
  title, a Sub/Dub switch (`audio_keys` from `/anime/stream`), AniList sync state,
  and previous/next episode.
- `EpisodeRail` replaces the notes panel.
- `SkipCue` gives "Skip opening" / "Next episode" from the source's timings, with
  auto-skip as setting `anime_auto_skip`; those timings also become chapters.
- `NextUp` is an 8s countdown into the next episode when one ends.
- `useAnimeShow` reads the same `/anime/media` + `/anime/episodes` the title page
  does, through `useShared`, and `components/player/anime/episodeList.js` builds the list
  and player items for both.
- Switching episodes is `close()` + `open()`. A Sub/Dub choice sticks per show for
  the session (`rememberAudio`; the key's `l` field is rewritten by `keyWithAudio`).

The Screening Room (`pages/ScreeningRoom.jsx`, `/youtube`) opens on a control bar
(search all of YouTube — `?q=` —, the views, add channel, refresh) with no title or
blurb. Views are `?v=`: the programme (the newest upload on a big screen beside a "just
in" list and anything live, then continue watching, the Projection, one shelf per
channel busiest-first with "quiet lately" ones folded into chips, and a random reel),
`latest` (every upload in day groups, `?ch=` channel filter, `?hw=1` hide watched,
play-all, mark-seen) and `live`. Its pieces live in `components/screening/`: `tiles.jsx`
(`VideoTile`, `VideoRow`, `Shelf`, `Wall` — anything that shows a YouTube video uses
these, SavedPage included), `feed.js` (`useShared`, a small deduping client cache so the
console index and the page share one feed request; `useSeen` — "new" is per channel,
until you watch it or open the channel, kept in localStorage `tubcal.screening.seen`),
and `ScreeningIndex.jsx` (the console index: views with counts, up next, channels with
new counts). Tiles carry an up-next button (`QueueButton`) that feeds `usePlayer`'s
queue, which auto-advances when a video ends. Channel, playlist and history pages keep
their tab/sort/search in the URL too.

**YouTube links from other apps** (Settings → Playback → "Open YouTube links here"; the
Screening Room's module) open in Tubcal:
- `server/youtube_links.py` is stdlib-only and is also the handler itself. Switching on
  (`POST /api/youtube/links`) copies it to `~/.local/share/tubcal/links/open-link.py`
  with a `links.json` (the browser that had the links, the port), writes
  `tubcal-links.desktop` and makes it the `xdg-mime` default for `x-scheme-handler/http`
  and `/https`. The desktop then runs that copy with the system's python3 for every web
  link another app opens: `tubcal_path(url)` maps a YouTube link Tubcal can show to a
  Tubcal address, and the link opens there in the old browser when `/api/health` answers
  with the Screening Room; anything else goes to that browser unchanged. Links clicked
  inside a browser never reach it. `main.py` refreshes the copy at start; switching off
  (and `install.sh` on uninstall or when the Screening Room goes: `links_off`) restores
  the old default. Keep the file importable on its own and Python 3.8-compatible, and
  the Exec line unquoted where it can be: xdg-open's own reader (bspwm and other bare
  window managers) takes quotes literally and silently falls back to `$BROWSER`.
- `/youtube/open?v=&t=` / `?channel=@handle` (`pages/YoutubeLink.jsx`) is where a link
  lands: it plays the video over the Screening Room or looks up the handle, then replaces
  itself.
- The phone: the `.YoutubeLinks` activity-alias in the manifest (disabled until the
  switch, which talks to `window.TubcalAndroid.youtubeLinks/setYoutubeLinks`) catches
  YouTube addresses; Android 12+ also wants the user's OK under "Open by default".
  `MainActivity` asks `GET /api/youtube/link?url=` for the route and hands on what Tubcal
  can't show; while the alias is on, its own YouTube links go to the YouTube app or the
  browser by package so they can't loop back. `MainActivity` is `singleTask`, so a link
  reaches the running app. Tests: `tests/test_youtube_links.py`.

The Edition (`pages/Edition.jsx`, stories in `components/edition/Stories.jsx`) is
laid out as a front page:
- **Nameplate:** issue and date in one ear. The other ear shows your reading: a ring
  that fills, replaced by a 読了 stamp once the paper is done, and "headlines only"
  linking to the Edition's settings on a wire paper.
- **Strip:** page-turns, the back-issue drawer (`?d=`), Next unread, Mark all read,
  Recompose and a settings link.
- **The front:** the lede (headline over a picture-and-copy spread, a size down when
  it runs long), two stories down a rail, the rest of the columns ruled in a row,
  then In Brief by room. In Brief's groups take width by line count, so a long Wire
  flows into columns.
- **Follow bar:** past the nameplate, a sticky bar with progress and Next unread.
  Sticky wrapper is 0px tall; no `backdrop-filter`, which dropped its background in
  Firefox.
- **Copy:** an edited story has a dek and body (drop cap on the lede). A wire paper
  shows numbers where the dek goes, and its "body" is raw source snippets, so it
  renders as a labelled, cleaned (no links or hashtags), 3-line excerpt.
- **Keys:** `u` next unread, `[` `]` older/newer paper. Ticks are per paper in
  localStorage `tubcal.edition.read` (`components/edition/readMarks.js`).
- **Animation:** letters pressed in, the rule drawn out, stories revealed on scroll
  (`useReveal`: IntersectionObserver plus a MutationObserver for late rows; still
  screens show everything), papers swinging in from their side, the lede picture
  developing, ticks drawing, a press roller while recomposing.
- **Polling:** the presses watcher reloads only on a `built_at` it hasn't seen; an
  unconditional reload restarts the watcher and loops.
- **Layout** follows container queries `page` (the paper) and `lede`, not the
  viewport. Beside a docked console (~860–950px) the lede spans the width and the
  rail becomes a row of two.

**Fast mode** (Settings → Appearance, setting `fast_mode`) turns off every animation
and transition:
- `serve_index` stamps `<html data-fast>` so even the first paint is still, and
  `state.jsx` keeps it in sync afterwards.
- The rule in `styles/base.css` collapses animations to 1ms with no delay rather than
  removing them, so entrances still land and `animationend` (the phone's
  swipe-away) still fires. Loader and refresh spinners are exempt.
- Script-driven motion asks `lib/motion.js`: `isStill()` (fast mode or reduced
  motion) and `scrollMotion()` for `scrollIntoView` behaviour. New smooth scrolls
  and JS animations should use them.
- Tests: `tests/test_fast_mode.py`.

The Wire (`pages/Wire.jsx`) is a teletype board over HN's six lists (`?l=`
top/best/new/ask/show/job — `hackernews.LISTS`; the last one chosen is also saved
as the `hn_list` setting) and an Algolia search (`?q=`, `?by=date`, `?t=` day/week/
month/year window → `hackernews.search_url`). Lines show domain, a points-per-hour
heat gauge and comment counts with "+N" since your last visit; read stories dim.
The open story is `?s=<hn_id>` (pushes history): its discussion opens beside the
board in `components/wire/HNReader.jsx` when the page is ≥980px wide, otherwise as a
`ReaderSheet` — the same sheet the Edition and Saved use for HN stories. The reader:
article button, Ask/Show post text (`story.text_html`), OP marks, click-a-rail to
fold, fold-all, and comments new since your last visit marked with a chip that
walks through them (`components/wire/seen.js`, localStorage `tubcal.wire.seen`).
HN HTML goes through `HnHtml.jsx` (allow-list walk, ">" paragraphs drawn as quotes,
HN item links opened in the reader). A story line is `components/wire/StoryLine.jsx`
(shared with By topic). A YouTube link (a story's headline or reader button, a
comment's, an Edition HN story's, a Reddit link post's) plays in the player through
`usePlayLink`/`playableHere` (`components/player/watchLinks.js`, only with the
Screening Room) once its details are in (history keeps its title and channel; a
dead one offers YouTube instead); Ctrl/middle-click still go out. A `ReaderSheet`
(z 60, over the player) hides while the player is expanded and leaves it Esc. Tests:
`tests/test_wire.py`.

**By topic** (`/hackernews/topics`, `pages/ByTopic.jsx`; the `topics` module, which needs
the Wire; only with 3D objects on, otherwise one line saying so) sorts the front page's 100
hottest stories into five topics the local AI names, and spikes the rest:
- Server: `server/sources/hn_topics.py`. `hackernews.top_items(100)` (HN's own order,
  each story's `extra.rank`). Stage 1, one call over all the headlines, names five topics
  (`parse_topics`: exactly five, distinct, short, no catch-all like "Other"). Stage 2,
  five calls of 20, puts each headline under a topic or 0 (`parse_sort`: junk → 0, an
  answer covering under half → asked again). One retry per call; then a batch is spiked
  as jammed, or at stage 1 the sort is jammed. A daemon thread does it (one at a time);
  `_state` carries a partial payload rewritten after each batch, and the finished one goes
  to the cache table (`cache.put("hn:topics", …)`, `TTL_HN_TOPICS`). The model is
  `llm.chat_model()` (the Edition's Writer, else the Archive's; the Edition uses it too).
  `server/api/topics.py` (`topics_bp`): `GET /api/hackernews/topics` only reads; `POST
  …/topics/sort` starts one (503 with the reason when Ollama or the model is missing).
- Page: polls every 1.5s only while a sort runs (and replaces its state only on a real
  change), asks for a sort once a visit when the last is over an hour old. `?t=` the topic
  facing you (1–5 keys), `?s=` the reader sheet.
- The machine, `components/topics/` (`Sorter.jsx` + `sorter.module.css`): a
  five-sided column on a turntable, a glass dome (lamp + model plate) on top, a tape reel
  of headlines (SVG `textPath`) and a spike. While sorting it turns slowly, the plates are
  stamped with the topic names, and each batch's slips fly (Web Animations, made outside
  React) into their wedge or onto the spike. When the sort is in, the wedges slide out
  and each front unfolds into a wide panel of `StoryLine`s; then it turns with
  `lib/turntable.js`. Sizes are worked out in JS from the stage and handed to the CSS as
  px custom properties; the open/close sequence is CSS transitions with delays each way.
  The fronts unfold by `left`/`right`, not a transform: an animated transform inside a
  face that's turned in 3D gets its own compositor layer, and Chrome then paints the
  wrong faces until it settles. The turned faces are only for show (all `inert`): while
  the machine is still (`data-still`, not during `data-late`) a flat copy of the facing
  panel (`.front`) stands exactly over its twin, for sharp text, and takes the clicks,
  focus and h/l edge turns (the turntable's `front` ref); the two hand their scroll
  position over through `onStill`. When the sort ends, the turntable squares the column
  up from wherever the slow spin left it.
- The Social bar and the Wire link to it only when `hasModule('topics')` and 3D is on.
- Tests: `tests/test_topics.py`.

The GitHub room (`pages/Github.jsx`, `/github`) borrows git's own visual language:
lanes and nodes, release tags cut like luggage tags (`TagLabel`), short hashes,
+/− diffstat blocks. Its pieces are in `components/github/` (and `lib/gh.js`: paths,
`ghRoute` for github.com links, linguist colours, `useGhAccount`):
- Down the left, a list of refs (the views, the current one starred like `git
  branch`), the account card with the last 16 weeks of contributions, and the
  API budget. Views are `?v=`: activity (`Graph.jsx` — each day a trunk, each repo
  a branch in its language colour; busy days fold, squash commits fold into their
  PR; or the linked account's GitHub feed), releases (a rack of tags by week),
  trending (`?p=`, `?lang=`, `?tk=devs`), following (cards), clones, and with an
  account inbox / work / stars. Search (`?q=`, `?in=` repos|users|issues|code)
  sits over every view; a pasted github.com link or owner/repo opens it here.
- `/github/r/:owner/:repo` (`pages/GithubRepo.jsx`): the name plate (owner / name,
  the slash in the language's colour), tabs `?t=` readme|code|commits|issues|
  pulls|releases|people, facts down the side (52-week ridge, the local clone or
  a Clone button). Code is `?path=&ref=`; files are highlighted by `Code.jsx`
  with the editor's own grammars (`languageFor`) and `@lezer/highlight`'s
  `classHighlighter`, lines marked by `#L12-L20`; "Edit locally" opens the clone's
  copy in the Composing Room. Threads `/issues/:n`, `/pull/:n` (`?tab=files`)
  draw the conversation on a lane and can comment with a token; `/commit/:sha`;
  `/github/u/:login` (`pages/GithubUser.jsx`) has the contribution calendar
  (`Calendar.jsx`). `Diff.jsx` renders patches; `GhHtml.jsx` renders GitHub's HTML
  and routes its links in-app (relative README links open the file).
- The Coding frame's title bar carries the path into the repo, and the GitHub key
  shows unread notifications. Saved GitHub things (repo, release, issue, pull,
  commit, ghuser) open their page here (`itemPath`); the phone opens them on
  github.com. Settings → Accounts has the same link panel (`LinkAccount.jsx`).

The Anime's views (Browse, Seasons, Schedule, My List, Ledger, Community, Channel,
Social) have no header or tab strip: they're chosen from the index, a file tree
built in `components/anime/AnimeTree.jsx` that the Video console shows under "The
Anime" (`AnimePlaces`; `buildTree` is the one place the views and their sub-places —
shelves with counts, next season, Ledger anchors, the inbox badge — are listed;
`AnimeLayout` adds the one-line path bar over every anime route). It becomes chip rows
on phones. Views live in `components/anime/` with their own CSS module and a
deliberately different layout; `pages/Anime.jsx`'s default export only renders the
view the URL names; card/badge/URL-state helpers they all share are in
`components/anime/shared.jsx` (not in `pages/Anime.jsx`), charts in
`components/anime/charts.jsx` (single-series in `--c-anime`, CSS tooltips via
`data-tip`, a table twin for each). Heavy detail-page sections (the franchise guide)
load on `useInView` to save AniList budget. My List's titles are `components/anime/WatchList.jsx`, in poster or register
(`?view=rows`) form:
- `watchState` is the pure "where you are": watched / aired / total, what's left
  and how long, the next episode, a half-watched episode to resume, and the next
  airing.
- `usePlayEpisode` plays an episode from the list through `/anime/episodes`
  (warmed on hover), with the same `episodeItem` as the title page.
- Both live in `components/player/anime/watching.js` (re-exported by WatchList.jsx), with no
  CSS attached, so the eager home screen can use them.
- What a title offers follows its shelf: next episode and +1 while watching,
  Start for Planning, the score for Completed, and a countdown when you've caught
  up on something airing.
- The register has column headings, and "Gathering dust" is folded to one line
  there (`collapsible`).

The title page's "Your list" deck is `components/anime/ListPanel.jsx` (desktop only;
the phone has its own title page):
- A shelf rail. Completing from it also marks every episode watched.
- Two wells. *Where you are* has a counter you can type into and a tape of
  episode cells (a continuous strip past 52 episodes). It also has −/+1,
  play/resume (`watchState` + `usePlayEpisode` from `WatchList.jsx`) and Finish.
  *Your score* has `ScoreDial`, the words, and how it sits against AniList's average.
- The record, an index card with tabs (`?rec=`): By category, Journal (dates,
  rewatches, time watched; `updated_at`/`created_at` come from the detail query),
  Notes, and Lists & privacy.
- Remove takes two presses.

Scores are one vocabulary across the room: `components/anime/scoring.js` holds the
pure maths (words, tens, `categoryAverage`). `Scoring.jsx` has `ScoreDial` and
`CategoryScores`, one segmented meter per advanced-scoring category. Its `confirm`
mode is read-only until Edit and writes only on Save; the phone uses it.

The title page's episode section is
`components/anime/Episodes.jsx`. A desk works out where you are from AniList
progress *and* local resume points, and shows a per-episode reel. Below it is a
contact sheet of tiles: AniList stills, or a numeral "slate" when an image is shared
by several episodes (that's series art, not a still). Long-runners page in fifties
(`?eps=`), opening on your stretch.

Social (`?tab=discuss`, `components/anime/SocialDesk.jsx`) is a desk bar (you, your
counts, the faces you follow, Inbox / Post / New thread) over one of: the forum
(`Forum.jsx` — master-detail: thread list left, `ThreadView` from `Thread.jsx` in a
sticky pane right; the open thread is `?t=` and *pushes* history so Back closes it;
read receipts per thread in localStorage), the activity stream (`Activity.jsx` —
a timeline; anime-only via `anilist._activity_filter`, a person's own stream adds
messages), the inbox, or people (following / followers / find). People are drawn
one way everywhere by `Person.jsx`: `PersonAvatar` (ring = their AniList profile
colour, initials fallback, supporter mark — `_norm_user` carries `color`/`donator`
for this), `UserLink` (name → `/anime/user/:name`, with a lazy hover card from
`/user/<name>/card`), `FollowButton`, `PersonCard`; `asPerson()` turns `/anime/me`
into the same shape. Full pages: `/anime/user/:name` (`pages/AnimeUser.jsx`, the
profile; your own opens `ProfileStudio`), `/anime/thread/:id` and
`/anime/activity/:id` (`pages/AnimeThread.jsx`, where inbox rows land). Every
writing box is `MarkdownComposer` (`Composer.jsx`): toolbar + shortcuts, localStorage
drafts, and a live preview of the post *as others will see it* — rendered in the
browser per keystroke (`markdown.js`, AniList's dialect) then swapped for AniList's
own render on a pause (`POST /anime/markdown`, ≥8s apart per box, memoised
server-side in `_MD_MEMO`). All AniList HTML goes through `RichText.jsx`'s
`sanitizeAniHtml`/`AniHtml` (allow-list, veiled spoilers, AniList links routed
in-app). Posting returns AniList's rendered HTML, so new comments/replies/statuses
are inserted in place instead of refetching.

The curtain call (`components/anime/CurtainCall.jsx`) is the screen after you
finish a season: rate it (a 1–10 tile row with words, or stars/faces, in the
viewer's own score format), score it by category (`CategoryScores`, with the
viewer's categories from `/anime/me`; live on desktop, Edit → Save on the phone via
`__TUBCAL_APP__.phone`; an account with advanced scoring off is offered a switch),
the finale's episode thread (`ThreadView` with
`composerFirst`; or start that thread if AniList has none), an inline `ReviewForm`
(its score seeded from the rating, drafts kept in localStorage), and the next ≤3
sequels one tap from Planning/Watching — or a "終 · series finished" card. The
trigger lives in `state.jsx`'s `flushAnime`: an edit touching progress/status that
comes back from AniList as COMPLETED (AniList completes an entry itself when
progress reaches the finale) dispatches `anime-completed` unless the entry was
already completed. `CurtainCallHost.jsx` (mounted at the app root, lazy-loads the
screen) queues those, waits while the player is expanded, and shows an automatic
call once per title and only for a FINISHED season; the title page's "Curtain call"
button opens it by hand (`openCurtainCall`). Data: `GET /anime/finale/<id>` →
`anilist.finale` = media() + viewer score format + `episode_thread` (Release
Discussion threads matched by `match_episode_thread`) + `sequel_chain` (SEQUEL hops
via `pick_sequel` over the cached `relations_batch`) + your list status for each.

The anime routes (`/anime`, `/anime/:id`, `/anime/voice/:id`, `/anime/character/:id`,
`/anime/studio/:id`) are wrapped in a shared layout route (`AnimeSection` in `App.jsx`,
nested in the Video channel's layout) that renders `AnimeLayout`, and mounts one
`AnimeCalcProvider` (`components/anime/WatchCalculator.jsx`) across the whole section
— "The Reckoner", a watch-time calculator docked in the page's side margin. Hovering
any `AnimeCard`/`BrowseCard`/detail dossier arms it (via `useAnimeCalc().hoverProps`,
tracked in a ref so the card wall never re-renders on hover); tapping `C` tallies the
next *unwatched* episode (progress from `list_entry` + the sync overlay, capped at
aired-so-far = `next_episode - 1`), each further `C` extends the run. It sums per-episode
`duration` (AniList's field; falls back to 24 min, flagged "estimated") into a total and
a live "start now, finish at…" wall-clock, and persists the plan to `localStorage`. The
`C` handler stands down for modifiers, text fields, an expanded player/editor, and the
1s window after a `g` (so the `g c` → editor room-jump chord still wins). The dock seats
itself in the margin when it fits (≥ `PANEL_W` of side space past the 1280px shell) and
floats/rails otherwise.

## Conventions

- **Licensing.** Tubcal is GPL-3.0-or-later (`LICENSE`). Anime playback builds on
  GPL-3.0 projects (ani-cli's method, anipy-api, weeb-cli), credited in
  `THIRD_PARTY_NOTICES.md`. Add a runtime dependency or a borrowed method there too.
  `frontend/src/build/legal.mjs` is a Vite plugin that writes `dist/legal/`: the
  licence, the notices, and every bundled npm package's licence text. Settings → About
  shows them, as GPL §5d asks of an interactive program. It sits under `src/` so the
  Android build gets it through its `pc/` copy, which sets its own `__TUBCAL_APP__`.

- Backend API endpoints return `ok(data)` / `err(msg, status)` — never bare `jsonify`.
- New external fetches go through `server/httpc.py` and are wrapped in `server/cache.py`
  with a TTL constant added to `server/config.py`.
- **Only this machine's pages.** Binding to 127.0.0.1 keeps other machines out,
  not other websites. `server/localguard.py` runs before every request (a
  `before_request` in `create_app`) and refuses a `Host` that isn't a loopback name
  or in `TUBCAL_ALLOWED_HOSTS` (DNS rebinding), an `Origin` that isn't Tubcal's own
  page (this machine at `config.PORT` or a Vite dev port, `TUBCAL_DEV_PORTS`; another
  local server's page is another site. WebSockets ignore CORS, and `/api/editor/pty`
  is a shell), and `/api/` subresources marked `Sec-Fetch-Site: cross-site`. Top-level
  navigations into a tab pass (OAuth callbacks; not a cross-site frame), so a GET
  under `/api/` must never change anything, and every `/api/` response is a sandboxed,
  script-less document if opened (`default-src 'none'; sandbox`, `nosniff`, set in
  `create_app`). Requests with none of those headers (curl, the launcher, the TUI,
  tests) pass. Every response carries `frame-ancestors 'self'` and `Referrer-Policy:
  no-referrer`. Never add CORS headers or a route that sidesteps it. Tests:
  `tests/test_localguard.py`, `tests/test_hardening.py`.
- **Only this account.** Every account on the computer can open 127.0.0.1 too, so
  `server/peers.py`'s `OwnUserOnly` (main.py's `request_handler`) asks the kernel who
  owns each accepted connection (netlink sock_diag, else `/proc/net/tcp`; ~50 µs, once
  per kept-alive connection) and answers anyone but this user or root with a 403;
  `TUBCAL_PEER_CHECK=0` turns it off. On the phone every app shares 127.0.0.1 and
  can't ask the kernel, so there the API wants the app's access key instead:
  `TubcalService.KEY` (new per process) → `android_main.start(key)` →
  `config.ACCESS_KEY`; the WebView has it as the `tubcal_key` cookie, Kotlin sends
  `X-Tubcal-Key`, only the OAuth callbacks go without. The WebView never requests
  another loopback port (`shouldInterceptRequest`), follows only its own server's
  pages and opens outside only web/mail/tel/geo/market links; a notification's route
  is followed only with the key in its intent. Tests: `tests/test_peers.py`,
  `tests/test_localguard.py`.
- **Remote HTML and links.** `sanitizeHtml` (`lib/format.js`) is a DOM allow-list:
  tags, attributes, links to the web or relative, pictures only from the web, ids
  prefixed `user-content-`; AniList's HTML goes through `sanitizeAniHtml`, synopses
  included. A URL from content reaches `window.open` only through `openWeb`/`webUrl`
  (the phone's `openExternal` checks the same), the server keeps only http(s)/in-app
  links on saved entries and feed items, and the TUI hands a browser only http(s)/
  mailto (`links.web`: a link starting with `-` would be a browser option).
- **Text in the terminal.** `tui/safetext.harden()` (run when `tui/app.py` loads)
  widens Rich's and Textual's control-code tables to all C0 but tab/newline, DEL and
  C1, so a title or comment can't write the clipboard (OSC 52), fake a link (OSC 8)
  or retitle the window; `safetext.plain` for anything printed outside Textual.
  Tests: `tests/test_tui_safetext.py`.
- **Cookie containment.** `httpc`'s `session` is shared process-wide, so its jar
  accumulates whatever hosts set — scraping a YouTube channel page seeds
  `VISITOR_INFO1_LIVE`/`YSC`/`__Secure-YNID`, which requests then merges into every
  later call to that host. For anonymous reads that is a linkability leak: one
  stable pseudonymous id spanning search, feeds and playback. So `httpc.get`/`post`
  take `anonymous=True`, routing through `anon_session` whose policy neither stores
  nor sends cookies; an *explicit* `Cookie` header still goes out, which is what
  keeps the YouTube consent cookie (`SOCS`) working. Every YouTube read is
  anonymous — the only deliberate exception is `get_account_channel_ids`, which
  carries the user's own OAuth bearer token. Playback (googlevideo) is anonymous
  too, defensively: that's a different domain so the youtube.com jar never reached
  it, but the property shouldn't depend on that. `tests/test_httpc_anon.py` AST-sweeps
  `youtube.py` and fails if any call site is neither anonymous nor authenticated, and
  sweeps Reddit, HN, the Workbench, AnimeThemes, AniList, InnerTube and the Archive's
  audio download for anonymous/public-only calls (Reddit's `loid` would otherwise tie
  logged-out reads together and to a later login). Every yt-dlp
  command line carries `YTDLP_ANON` (`--no-cookies --no-cookies-from-browser
  --no-mark-watched`), so a user yt-dlp config with browser cookies can't sign
  Tubcal's resolves in (`tests/test_server_privacy.py`).
- **Addresses a third party chose.** The anime proxies (`/api/anime/hls/*`, `/sub`,
  `/stream/<key>/data`) fetch whatever a source's playlist names, so they go through
  `httpc.public_session` (`public_only=True` on `get`/`stream_get`): no cookies, and
  each new connection resolves the host, refuses unless every address is public
  (`httpc.public`) and connects to an address it checked, redirect hops included. A
  refusal raises at once (`httpc.refused(e)`) and the proxy answers 403. A request
  through the user's own proxy is left to that proxy. `relay()` keeps the upstream's
  `Content-Type` only when it names media (else the endpoint's own), with `nosniff`
  and a sandbox CSP: a link anywhere can open `/api/anime/sub?u=<their page>` in a tab,
  and relaying `text/html` would run it as Tubcal. Tests: `tests/test_public_fetch.py`,
  `tests/test_hardening.py`.
- Configuration is env-driven through `server/config.py` (all optional, `.env` copied
  from `.env.example`); user-facing settings that can change at runtime are stored in the
  DB `settings` table and read via `db.get_setting()`.
- Tests point the app at a throwaway DB via the `client` fixture in `tests/conftest.py`
  (monkeypatches `config.DB_PATH`); tests never touch `data/tubcal.db`.
- Heavy or native dependencies (anipy, weeb-cli, rapidfuzz, numpy, faster-whisper,
  flask-sock) are imported lazily inside the function that needs them and guarded by
  try/except, so minimal runtimes — including the Android/Chaquopy build — still boot
  with the feature simply reporting itself unavailable. Never import them at module
  top level.
- **Module seams.** Outside a module (modules.ini), never import its files at module
  level (server) or statically (frontend): check `modules.has()` / `hasModule()` and
  import inside the function / through `moduleLazy`. A new file in a module's folder is
  that module's; a file the core needs goes in the core. `tests/test_modules.py`.
## Important
Maintain ~/Projects/papercuts.md, a global log shared by all my Claude sessions of anything that slowed down development. When you lose time to one mid-session, append date · symptom · fix · project. Check this file first when tooling fails mysteriously. *IGNORE THIS IF THE FILE DOES NOT EXIST OR DOES NOT HAVE THE PURPOSE MENTIONED*


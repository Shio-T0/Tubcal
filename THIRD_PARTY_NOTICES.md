# Third-party notices

Tubcal is licensed under the GNU General Public License, version 3 or (at your
option) any later version (see [LICENSE](LICENSE)).

## ani-cli

- Project: https://github.com/pystardust/ani-cli
- Licence: GNU General Public License v3.0 or later (GPL-3.0-or-later)
- Copyright: the ani-cli contributors

`desktop/modules/anime/src/backend/mod.rs` uses the method ani-cli (5.1) uses to reach episode
streams:
- which hianime.at pages to ask;
- that the ZokoAnime embed carries the player config;
- the `otaku-embed-v1` key that config is XOR-ed with.

It's a separate implementation written in Rust for Tubcal. It doesn't copy ani-cli's
script, but its page patterns necessarily match the same pages.

## The desktop app (`desktop/`)

The Rust desktop application
bundles two pieces of artwork:
- The icons in `desktop/core/ui/icons/` and in the modules' `ui/icons/` are from [Lucide](https://lucide.dev): ISC
  licence, © Lucide Contributors, with parts © Cole Bemis (Feather, MIT).
- `desktop/core/ui/fonts/GildaDisplay-Regular.ttf` is
  [Gilda Display](https://github.com/etunni/gilda-display) by Eduardo Tunni: SIL Open
  Font License 1.1, whose text is in `desktop/core/ui/fonts/GildaDisplay-OFL.txt`. It is
  unmodified, and is compiled into the program.

Cargo builds it from these crates and their dependencies (`desktop/Cargo.toml` and
`desktop/Cargo.lock` list them all). Some are only in the module that uses them,
so only on a computer that has it: librqbit and Tokio in P2P streams,
dom_smoothie in News, the mail libraries in Mail, the Matrix ones in Chat,
shakmaty and iroh in Minigames, Sumidoku in Read, LiveKit and WebRTC in Calls, and
sonora in the Assistant.
- The backend also uses httparse, regex, percent-encoding, subtle, getrandom, strsim and html-escape.
- Film streaming uses [librqbit](https://github.com/ikatson/rqbit) (Apache-2.0),
  Tokio, tokio-stream and tokio-util (MIT), and tempfile and fs4 (MIT or Apache-2.0).
- [Slint](https://slint.dev): the interface toolkit, used here under its GPL-3.0
  licence. `desktop/vendor/i-slint-compiler` is a copy of its compiler with a change
  of Tubcal's, described in `desktop/vendor/README.md`; it runs only while Tubcal is
  built.
- [libloading](https://github.com/nagisa/rust_libloading) (ISC), which opens the
  modules and libmpv, and [zip](https://github.com/zip-rs/zip2) (MIT), which unpacks
  them.
- Videos and podcasts play in [mpv](https://mpv.io)'s library (GPL-2.0-or-later or
  LGPL-2.1-or-later, by build). A Tubcal built from the repository opens the
  computer's own; the released modules bring one (below).
- ureq, url, serde, serde_json, image, glow, chrono, sha2, arboard, open, libc and
  anyhow: MIT or Apache-2.0 (some also Unlicense or Zlib).
- For the News room, which reads feeds and article pages itself:
  [feed-rs](https://github.com/feed-rs/feed-rs) (MIT) for RSS, Atom and JSON Feed;
  [dom_smoothie](https://github.com/niklak/dom_smoothie) (MIT), a Rust port of
  Mozilla's [Readability.js](https://github.com/mozilla/readability) (Apache-2.0),
  for cutting an article page down to its text; dom_query and html5ever (MIT or
  Apache-2.0) and selectors (MPL-2.0, from Servo) to read HTML; encoding_rs
  (Apache-2.0 or MIT, with WHATWG data under BSD-3-Clause); jiff (Unlicense or MIT);
  and for secure connections rustls (Apache-2.0, ISC or MIT) on
  [AWS-LC](https://github.com/aws/aws-lc) (aws-lc-rs/aws-lc-sys: ISC, Apache-2.0,
  MIT and BSD-3-Clause parts, with code from OpenSSL and BoringSSL), with
  webpki-roots (Mozilla's root certificates, CDLA-Permissive-2.0).
- For the Anime room: four shaders of [Anime4K](https://github.com/bloc97/Anime4K) 4.0.1
  by bloc97, in `desktop/modules/anime/src/anime4k/`, for upscaling episodes. The files are
  unmodified; Tubcal leaves out one's size condition when it hands them to mpv. Three
  are under the MIT licence, whose text is in `LICENSE` beside them, and the
  `AutoDownscalePre` one is in the public domain (Unlicense).
- For the Read room: a cut-down copy of [Sumidoku](https://github.com/Sumidoku/Sumidoku) 1.24.0
  (MIT), a manga server, in `desktop/vendor/sumidoku`, with the data types of
  [Aidoku](https://github.com/Aidoku/aidoku-rs)'s library for sources (MIT, © 2022-2025
  Skittyblock). Their licences are beside them, and `desktop/vendor/README.md` says what was changed.
  It brings
  [axum](https://github.com/tokio-rs/axum) and tower (MIT);
  [wasmi](https://github.com/wasmi-labs/wasmi) (MIT or Apache-2.0), which runs the sources;
  [boa](https://github.com/boa-dev/boa) (Unlicense or MIT) for the JavaScript some have;
  [sqlx](https://github.com/launchbadge/sqlx) (MIT or Apache-2.0), whose SQLite half is in
  `desktop/vendor/sqlx-sqlite` with a change of Tubcal's, described in `desktop/vendor/README.md`;
  scraper (ISC); rav1e and ravif (BSD-2-Clause and BSD-3-Clause), exr and brotli (BSD-3-Clause)
  for pictures and transfers; and ICU4X with Unicode data (Unicode-3.0).
- For the Podcasts room: [quick-xml](https://github.com/tafia/quick-xml) (MIT) to
  read feeds and OPML files, and encoding_rs (as above) for feeds that aren't in
  UTF-8.
- For the Mail room, which talks to your mail servers itself:
  [imap](https://github.com/jonhoo/rust-imap) and imap-proto (MIT or Apache-2.0);
  [mail-parser](https://github.com/stalwartlabs/mail-parser) and
  [mail-builder](https://github.com/stalwartlabs/mail-builder) (Apache-2.0 or MIT)
  to read and write mail; [pulldown-cmark](https://github.com/pulldown-cmark/pulldown-cmark)
  (MIT) for the composer's formatting; [rusqlite](https://github.com/rusqlite/rusqlite)
  and libsqlite3-sys (MIT), which build in [SQLite](https://sqlite.org) (public
  domain) for the copy of your mail kept on this computer and its search;
  [rfd](https://github.com/PolyMeilie/rfd) (MIT) for the file chooser (through
  the desktop portal on Linux: ashpd and zbus, MIT); base64 (MIT or Apache-2.0);
  and the same rustls and webpki-roots as above.
- For the Calendar room: [chrono-tz](https://github.com/chronotope/chrono-tz) (MIT or
  Apache-2.0), which has the [IANA time zone database](https://www.iana.org/time-zones) (public
  domain) built in; quick-xml, rusqlite with SQLite, rfd, base64, rustls and webpki-roots (as
  above). It's written from the standards for calendars (RFC 5545, 5546, 4791 and 6578) and the
  public documentation of Google Calendar, Microsoft Graph and Notion's MCP server, and has no
  code of theirs. The pictures of the months were made with an image model for Tubcal.
- For the Chat room: the
  [Matrix Rust SDK](https://github.com/matrix-org/matrix-rust-sdk) (matrix-sdk,
  matrix-sdk-ui and the crates beside them, Apache-2.0), with
  [Ruma](https://github.com/ruma/ruma) (MIT) and
  [vodozemac](https://github.com/matrix-org/vodozemac) (Apache-2.0) for the
  encryption; Tokio and futures-util (MIT or Apache-2.0);
  [cpal](https://github.com/RustAudio/cpal) (Apache-2.0) for the microphone;
  [unsafe-libopus](https://github.com/DCNick3/unsafe-libopus), a Rust translation
  of [Opus](https://opus-codec.org) (BSD-3-Clause), and
  [ogg](https://github.com/RustAudio/ogg) (BSD-3-Clause) for voice messages;
  [emojis](https://github.com/rossmacarthur/emojis) (MIT or Apache-2.0, with Unicode data under Unicode-3.0); zeroize
  (Apache-2.0 or MIT).
- For Calls: the [LiveKit Rust SDK](https://github.com/livekit/rust-sdks) (Apache-2.0),
  with LiveKit's build of [WebRTC](https://webrtc.org) (BSD-3-Clause) and what that has
  in it, among others [libvpx](https://chromium.googlesource.com/webm/libvpx),
  [libaom](https://aomedia.googlesource.com/aom) (BSD-2-Clause),
  [Opus](https://opus-codec.org) and [OpenH264](https://github.com/cisco/openh264) (BSD),
  and FFmpeg (LGPL-2.1 or later). The licences of all of it come with the module, in
  `WEBRTC-LICENSES.md`. Also [zune-jpeg](https://github.com/etemesi254/zune-image) (MIT,
  Apache-2.0 or Zlib), and [windows](https://github.com/microsoft/windows-rs) and
  [objc2](https://github.com/madsmtm/objc2) (MIT or Apache-2.0) for the cameras of Windows
  and Macs. How a call is written down in a Matrix room follows the Matrix proposals for
  MatrixRTC (MSC4143 and those beside it) and what
  [matrix-js-sdk](https://github.com/matrix-org/matrix-js-sdk) (Apache-2.0) does.
- For the Minigames room: [shakmaty](https://github.com/niklasf/shakmaty)
  (GPL-3.0-or-later) for the rules of chess;
  [iroh](https://github.com/n0-computer/iroh) (MIT or Apache-2.0, with parts under BSD-3-Clause)
  and its QUIC library noq (MIT or Apache-2.0) for games with a code.
  `desktop/vendor/iroh` is a copy of it with a change of Tubcal's, described in
  `desktop/vendor/README.md`;
  [reqwest](https://github.com/seanmonstar/reqwest) (MIT or Apache-2.0) for Lichess;
  Tokio, cpal, rustls and webpki-roots (as above). The puzzles in
  `desktop/modules/games/src/chess/puzzles.txt` are from
  [Lichess's public database](https://database.lichess.org) (CC0), and the names of
  the openings in `openings.txt` beside it from
  [lichess-org/chess-openings](https://github.com/lichess-org/chess-openings) (CC0). The computer
  player judges positions with the piece-square tables of
  [PeSTO](https://www.chessprogramming.org/PeSTO%27s_Evaluation_Function) by
  Ronald Friederich. The pictures in `ui/art/` were made for Tubcal with an image
  generator, and the pieces in `ui/pieces/` and the signs in `ui/signs/` were drawn for it.
- For the Assistant: [sonora](https://github.com/dignifiedquire/sonora) (BSD-3-Clause), a Rust port of
  WebRTC's audio processing, takes its own voice out of what the microphone hears;
  cpal (as above); bzip2 (MIT or Apache-2.0, with bzip2's own licence), flate2, tar and
  [ruzstd](https://github.com/KillingSpark/zstd-rs) (MIT) unpack what it downloads. The brush
  strokes in `desktop/modules/assistant/ui/art/` were made for Tubcal with an image
  generator.
- [Velopack](https://velopack.io) (MIT): the Windows installer, the Mac's .pkg,
  the Linux AppImage's runtime ([type2-runtime](https://github.com/AppImage/type2-runtime),
  MIT, with libfuse, LGPL-2.1, and squashfuse, BSD-2-Clause, built in) and the
  updater in each.
- On Windows also: windows-sys (MIT or Apache-2.0); and, to build it,
  embed-resource (MIT).

### Tubcal for Windows, macOS and Linux

A release is made by `desktop/bundle.py`, which pins each of these by version and
SHA-256. The installers carry the program, its core and Rust's standard library
(MIT or Apache-2.0); [LICENSE](LICENSE) and this file are in the install folder.
Tubcal as a whole is GPL-3.0. What follows comes only with the modules that use it:
libmpv with Videos, Anime, Films & Series and Podcasts, Node.js and yt-dlp with Videos, and
sherpa-onnx with the Assistant.
- Windows also has Microsoft's C runtime (`vcruntime140.dll`) in the install folder,
  which the Visual Studio licence allows a program to bring along.
- Windows: mpv's library, `libmpv-2.dll`, as built by
  [mpv-winbuild-cmake](https://github.com/shinchiro/mpv-winbuild-cmake) (release
  20261210, mpv commit afd386480c). It has FFmpeg and the other libraries it uses
  built in, GPL parts included, so it is under the GPL. The source: mpv at
  https://github.com/mpv-player/mpv, and the build scripts with every library's
  version at that repository.
- macOS: mpv's library and the libraries it uses (`*.dylib`), as
  built by [libmpv-darwin-build](https://github.com/media-kit/libmpv-darwin-build)
  (release v0.7.3, "video-full"): mpv 0.36.0 and FFmpeg 6.0 built without their
  GPL parts, so under the LGPL-2.1, with libass (ISC), FreeType (FreeType licence),
  HarfBuzz (MIT), FriBidi (LGPL-2.1), libpng (libpng licence), Mbed TLS
  (Apache-2.0), uchardet (MPL-1.1), libxml2 (MIT) and dav1d (BSD-2-Clause). The
  sources and the build recipe with every version are at that repository.
- Linux: mpv's library, `libmpv.so.2`, built by `desktop/linux/libmpv.sh` from
  [mpv](https://github.com/mpv-player/mpv) 0.42.0 (GPL-2.0-or-later) with
  [FFmpeg](https://ffmpeg.org) 9.1 (LGPL-3.0, its decoders and demuxers only),
  [libplacebo](https://code.videolan.org/videolan/libplacebo) 7.387.0 (LGPL-2.1, with
  glad's generated loader), [libass](https://github.com/libass/libass) 0.17.5 (ISC),
  [dav1d](https://code.videolan.org/videolan/dav1d) 1.5.5 (BSD-2-Clause) and
  [Mbed TLS](https://github.com/Mbed-TLS/mbedtls) 3.6.8 (Apache-2.0) built in. The
  script names each source's address and hash.
- [Node.js](https://nodejs.org) 26.15.0, for yt-dlp's YouTube challenges: MIT. Its
  licence, with those of what it bundles, is `node-LICENSE.txt` beside it.
- [yt-dlp](https://github.com/yt-dlp/yt-dlp): the Unlicense. Its programs for
  Windows, macOS and Linux bundle Python and libraries whose licences are in
  THIRD_PARTY_LICENSES.txt in each yt-dlp release.

- [sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx) 2.0.4 (Apache-2.0), with
  [ONNX Runtime](https://github.com/microsoft/onnxruntime) (MIT), as its project builds them. The
  libraries built into the first are listed in its repository.

- For the link between a computer and a phone (`desktop/link`, in the Phone module): iroh, as above,
  and [qrcode](https://github.com/kennytm/qrcode-rust) (MIT or Apache-2.0) to draw the code.

### What the Assistant downloads when you set it up

None of this is in Tubcal's releases. It comes from its own publishers, checked against
SHA-256 sums in Tubcal (the language models by Ollama), and only what you chose.
- The voice: [Supertonic 3](https://huggingface.co/Supertone/supertonic-3) by Supertone. Its
  code is MIT and the model is under the BigScience Open RAIL-M licence, whose
  Attachment A lists what it may not be used for.
- Hearing English and most of Europe's languages:
  [Parakeet TDT-CTC 110M](https://huggingface.co/nvidia/parakeet-tdt_ctc-110m),
  [Parakeet TDT 0.6B v2](https://huggingface.co/nvidia/parakeet-tdt-0.6b-v2) (the more accurate
  one for English, chosen in Settings) and
  [Parakeet TDT 0.6B v3](https://huggingface.co/nvidia/parakeet-tdt-0.6b-v3) by NVIDIA (CC-BY-4.0),
  converted and quantized by the sherpa-onnx project.
- Hearing Japanese, Korean, Arabic and Vietnamese: models by
  [Moonshine AI](https://github.com/moonshine-ai/moonshine). This Moonshine AI Model is
  licensed under the Moonshine AI Community License, Copyright © Moonshine AI Ltd. All
  Rights Reserved. The licence comes with the model. Powered by Moonshine AI.
- Hearing the other languages:
  [Omnilingual ASR](https://github.com/facebookresearch/omnilingual-asr) by Meta (Apache-2.0).
- Noticing speech: [Silero VAD](https://github.com/snakers4/silero-vad) (MIT). "Hey Tubcal": a
  keyword model of the [icefall](https://github.com/k2-fsa/icefall) project (Apache-2.0), trained on
  GigaSpeech.
- [Ollama](https://github.com/ollama/ollama) 0.40.25 (MIT), when there's none on the computer. Its
  graphics card libraries include NVIDIA's CUDA runtime, under NVIDIA's licence.
- The language models it offers are [Qwen 3.5](https://huggingface.co/Qwen) by Alibaba
  (Apache-2.0). Others in your Ollama have their own licences.

## The Android app (`android/`)

The Rust under its rooms is the desktop app's, with the crates named above for each room;
the notes for libmpv, yt-dlp, Node.js, sherpa-onnx, Slint and Velopack don't apply to it. It also has:
- [jni](https://github.com/jni-rs/jni-rs) (MIT or Apache-2.0), between Rust and Kotlin.
- [AndroidX](https://github.com/androidx/androidx) (Apache-2.0): Jetpack Compose with Material 3, Activity, Core,
  Lifecycle, WorkManager, [Media3](https://github.com/androidx/media) (the player) and CameraX (the camera in Chat
  and for the code that links a computer).
- [Kotlin](https://github.com/JetBrains/kotlin), kotlinx.coroutines and kotlinx.serialization (Apache-2.0).
- [OkHttp](https://github.com/square/okhttp) and Okio (Apache-2.0), and [Coil](https://github.com/coil-kt/coil)
  (Apache-2.0, with Accompanist, Apache-2.0) for pictures.
- In Videos, [NewPipeExtractor](https://github.com/TeamNewPipe/NewPipeExtractor) (GPL-3.0-or-later, © the NewPipe
  contributors), which reads YouTube's pages, with nanojson (MIT or Apache-2.0), jsoup (MIT), Protocol Buffers
  (BSD-3-Clause), Rhino (MPL-2.0) and jsr305 (BSD-3-Clause, annotations).
- In Computer, [ZXing](https://github.com/zxing/zxing) (Apache-2.0), which finds the code in the camera's picture.
- [Guava](https://github.com/google/guava) (Apache-2.0), which Media3 and CameraX use, and Android's desugared
  Java library (GPL-2.0 with the Classpath exception).
- Fonts, unmodified, under the SIL Open Font License 1.1, whose text is in `android/app/fonts-OFL.txt`: Gilda
  Display as above, and [Source Sans 3](https://github.com/adobe-fonts/source-sans) and
  [Source Serif 4](https://github.com/adobe-fonts/source-serif) by Adobe.

## Other services

- Episode streams come from hianime.at and its ZokoAnime embed. Tubcal includes no
  code or content from them.
- Films & Series speaks the protocol of [Stremio](https://www.stremio.com)'s add-ons,
  written from their [SDK's documentation](https://github.com/Stremio/stremio-addon-sdk).
  Titles, pictures, streams and subtitles come from the add-ons a person has: Stremio's
  Cinemeta, OpenSubtitles, WatchHub and Public Domain Movies to begin with. The list of
  other people's add-ons is Stremio's too. Tubcal has no code or content from any of
  them, and isn't made by Stremio or connected with them. "JustWatch" only opens
  [JustWatch](https://www.justwatch.com)'s search in the browser.
- The Podcasts room looks shows up in [Apple's podcast directory](https://podcasts.apple.com)
  through its public search. Episodes, pictures, notes and transcripts come from
  each show's own feed and belong to the show. Tubcal includes none of them.
- Free films in Films & Series play from the [Internet Archive](https://archive.org):
  only films [Wikidata](https://www.wikidata.org) (CC0) records as in the public
  domain or under a Creative Commons
  licence, or released 96 or more years ago (in the public domain in the United
  States), and then only Archive items that mark themselves public domain or
  Creative Commons too. Tubcal includes none of them; it plays them from archive.org.

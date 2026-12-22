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
so only on a computer that has it: librqbit and Tokio in P2P film streams,
dom_smoothie in News, the mail libraries in Mail, and the Matrix ones in Chat.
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
- [Velopack](https://velopack.io) (MIT): the Windows installer, the Mac's .pkg,
  the Linux AppImage's runtime ([type2-runtime](https://github.com/AppImage/type2-runtime),
  MIT, with libfuse, LGPL-2.1, and squashfuse, BSD-2-Clause, built in) and the
  updater in each.
- On Windows also: windows-sys (MIT or Apache-2.0); and, to build it,
  embed-resource (MIT).

### Popcorn API

The Films catalogue reader and on-demand lookup in
`desktop/modules/films/src/films/movie_api.rs` implement the movie format and YTS provider
from [Popcorn API](https://github.com/popcorn-official/popcorn-api) in Rust.

```
MIT License

Copyright (c) 2017 - popcorn-api - Released under the [MIT license](LICENSE.txt).

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

### Tubcal for Windows, macOS and Linux

A release is made by `desktop/bundle.py`, which pins each of these by version and
SHA-256. The installers carry the program, its core and Rust's standard library
(MIT or Apache-2.0); [LICENSE](LICENSE) and this file are in the install folder.
Tubcal as a whole is GPL-3.0. What follows comes only with the modules that use it:
libmpv with Videos, Anime, Films and Podcasts, and Node.js and yt-dlp with Videos.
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

## Other services

- Episode streams come from hianime.at and its ZokoAnime embed. Tubcal includes no
  code or content from them.
- The desktop app's Films room reads its films, people and dates from
  [Wikidata](https://www.wikidata.org) (CC0) and its words from
  [English Wikipedia](https://en.wikipedia.org), whose text is under the
  [Creative Commons Attribution-ShareAlike 4.0](https://creativecommons.org/licenses/by-sa/4.0/)
  licence. Posters and stills come from Wikipedia and
  [Wikimedia Commons](https://commons.wikimedia.org), each under its own licence. The
  week's ten come from Wikimedia's page-view counts. Each film's page links its
  Wikipedia article; Settings → Films says where everything comes from. Tubcal
  copies none of it into its files; it is read when the room asks for it. The room's
  "Look it up on JustWatch" button only opens [JustWatch](https://www.justwatch.com)'s
  search in the browser.
- The Podcasts room looks shows up in [Apple's podcast directory](https://podcasts.apple.com)
  through its public search. Episodes, pictures, notes and transcripts come from
  each show's own feed and belong to the show. Tubcal includes none of them.
- Free films in the Films room play from the [Internet Archive](https://archive.org):
  only films Wikidata records as in the public domain or under a Creative Commons
  licence, or released 96 or more years ago (in the public domain in the United
  States), and then only Archive items that mark themselves public domain or
  Creative Commons too. Tubcal includes none of them; it plays them from archive.org.

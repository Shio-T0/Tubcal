# i-slint-compiler, with a change of Tubcal's

`i-slint-compiler` is Slint 1.19.1's compiler from crates.io (GPL-3.0-only, or
Slint's own licences; see `i-slint-compiler/LICENSES`), without its tests and
benches. `desktop/Cargo.toml` puts it in place of the published one
(`[patch.crates-io]`).

The change is `i-slint-compiler.patch`, in `generator/rust.rs`. Slint can show a
component made elsewhere in a `ComponentContainer`, and can build globals into a
library others import, but as published neither works for components compiled to
Rust and loaded into a running window. The patch adds, for each window component:

- `new_hidden(window, globals…)`: a component that is never shown and holds the
  globals a module's pages share;
- `new_view(parent, index, globals)`: a page of the module in the window's
  `ComponentContainer`, on those globals;
- `new_embedded(parent, index, globals…)`: a page with globals of its own;
- `shared_globals()`: the window's globals, to hand to the above.

`core/src/shell.rs` (`host!` and `view!`) is where Tubcal uses them.

It also makes each component's table of items (`item_array`) at its first use
instead of as a constant. The table holds addresses of vtables that are in the core,
and on Windows a constant can't hold an address from another DLL, so a module
wouldn't link.

## A new version of Slint

1. Raise `slint` and `slint-build` in `desktop/Cargo.toml`.
2. Replace `i-slint-compiler/` with the same version from crates.io (`cargo
   download`, or the copy in `~/.cargo/registry/src`), without `tests` and `benches`.
3. `cd i-slint-compiler && patch -p1 < ../i-slint-compiler.patch`. Where it doesn't
   apply, the functions to look at are `generate_public_component`,
   `generate_shared_globals` and `generate_item_tree`.
4. Build the workspace, open a page of every module, and write the patch again with
   `diff -u` from the published file.

# iroh, with a change of Tubcal's

`iroh` is iroh 1.7.0 from crates.io (MIT or Apache-2.0; see its README), without its
tests, examples and docs, and without their entries in `Cargo.toml`. Minigames uses it for games with a code.

The change is `iroh.patch`: the list of TLS versions is made by a function
instead of being a constant. The constant held the address of something in rustls, which is
in the core, and on Windows a constant can't hold an address from another DLL.

For a new version, replace `iroh/` in the same way and `cd iroh && patch -p1 <
../iroh.patch`. If iroh no longer has such a constant, the folder and its line in
`[patch.crates-io]` can go. Only a Windows build shows it: `cargo xwin build`.

# Sumidoku, cut down to what Read needs

`sumidoku` is a copy of [Sumidoku](https://github.com/Sumidoku/Sumidoku) 1.24.0 (MIT, see
`sumidoku/LICENSE`), from its commit `b1939a0dc47e7b7b4084e6cb21e48137eda764bb`. Sumidoku is a manga
server with web pages. In Tubcal it's part of the Read room: `modules/read/src/read/built_in.rs` starts it and
calls its router directly, and nothing else can. Only what Read asks for is here:

- `server` (from `crates/server`) has the sources, their lists, settings and sign-ins, books and chapters, pages,
  covers, downloads, folders of files and the tasks that scan them.
- `wasm` (from `crates/wasm`, the crate `aidoku-wasm`) runs a source.
- `aidoku` (from `vendor/aidoku`) is the data a source and the server hand each other.

Taken out:

- the web pages, users and passwords, API keys, and settings read from files or the environment;
- the library, categories, history, updates, what's been read and its statistics: Tubcal keeps those itself;
- trackers, sync with other apps, backups, notifications, the outside helper for Cloudflare's checks and
  the log for viewing;
- OPDS, both as a catalogue it gives and as a source it reads;
- a source's own lists, filters, icons and deep links; ComicInfo files in downloads; smaller copies of covers;
  putting back and emptying what went from a folder; and its tests (the ones here are Tubcal's);
- from `aidoku`, all but the types: the functions, macros and builders are for writing a source.

Some of it was written again rather than only cut:

- `api/mod.rs` was one large file. The answers are in `api/manga.rs` and `api/sources.rs` now, with only the fields Read
  uses, and `api/mod.rs` has the addresses.
- `source/web.rs` is in the place of `routed.rs`: one client, which tries three times.
- `aidoku/src/lib.rs`, `canvas.rs` and `setting.rs` are the original's shapes in fewer lines. What crosses
  between a source and the server is written by postcard, which goes by the order of fields and
  variants, so that order must stay the original's.

A source is a stranger's program, and a list, a site or a comic file can be made to do harm. The original leaves more of
that to the server's owner, so these are Tubcal's, and have to stay when something is taken over:

- **Where requests go** (`wasm/src/reach.rs`). Only to the open internet, looked at in the address that's connected to and
  at every redirect. The way to a host at home is that the user typed it: `PUT /sources/{id}/settings` takes
  `typed=<key>` for a setting written by hand (`shops::by_hand`), and only its hosts, with the port, go in `server_state` as
  `source.<id>.reach`. A list and its packages may be on the list's own host. Every request the server makes goes through
  `source/web.rs`, and every one of a source's through `imports/net.rs`, with these doors.
- **Whose a source is.** `source.<id>.list` in `server_state` is the list it came from. Another list can't
  update it while that one is there. One that comes from another list later starts without the old settings, cookies
  and hosts. An update that can't be opened leaves the old package.
- **What it can take.** `runtime/held.rs` counts what the host keeps for a source; `runtime/stop.rs` ends one nobody waits for
  at its next call; `actor.rs` allows four threads a source; `pictures.rs` looks at a picture's size before reading it;
  `nesting.rs` and `aidoku/src/setting.rs` limit depth, since a full stack ends the whole app. `html_dom::read_html`
  reads a page in pieces, because a few tags can make a tree of any size.
- **Files.** What a zip says of its sizes isn't believed (`source::read_capped`), only regular files are opened, and
  `download::sanitize` makes names that are safe on Windows too. EPUBs and ComicInfo are gone through without comparing
  everything with everything.

Not solved: a script a source runs in boa can still fill the memory or the stack, and that ends Tubcal. boa has no
limit for either. A look at the script's text wouldn't help, for it can build what's too deep as it runs.

The tests are `wasm/src/tests.rs` and `server/src/tests.rs` (`cargo test --offline -p aidoku-wasm -p sumidoku-server` in
`desktop/`; `cargo test --workspace` leaves them out), and `modules/read/src/read/stranger_tests.rs` for the whole
server. The source in that one (`TRY`) is this text through the crate `wat`, with a `MangaPageResult` of one title,
written by postcard, at 64: its length plus 8 as four bytes, four empty ones, then the result.

    (module
     (import "defaults" "get" (func $get (param i32 i32) (result i32)))
     (import "std" "buffer_len" (func $len (param i32) (result i32)))
     (import "std" "read_buffer" (func $read (param i32 i32 i32) (result i32)))
     (import "net" "init" (func $init (param i32) (result i32)))
     (import "net" "set_url" (func $url (param i32 i32 i32) (result i32)))
     (import "net" "send" (func $send (param i32) (result i32)))
     (memory (export "memory") 1)
     (data (i32.const 16) "address")
     (data (i32.const 64) "…")
     (func (export "start"))
     (func (export "get_search_manga_list") (param i32 i32 i32) (result i32) (local $d i32) (local $n i32) (local $r i32)
       (local.set $d (call $get (i32.const 16) (i32.const 7)))
       (if (i32.ge_s (local.get $d) (i32.const 0)) (then
         (local.set $n (call $len (local.get $d)))
         (drop (call $read (local.get $d) (i32.const 1024) (local.get $n)))
         (local.set $r (call $init (i32.const 0)))
         (drop (call $url (local.get $r) (i32.const 1025) (i32.sub (local.get $n) (i32.const 1))))
         (if (i32.lt_s (call $send (local.get $r)) (i32.const 0)) (then (return (i32.const -3))))))
       (i32.const 64)))

`server/migrations` is the original's, unchanged and complete, also for tables nothing uses here. A database that's
there already keeps opening, and one from a newer Sumidoku can be compared by its number.

## A newer Sumidoku

There's no patch: too much is gone. Look at what changed in the original since the commit above, and take over
what concerns the parts that are here:

    git diff b1939a0dc47e..<new> -- crates/server/src/{source,internal,download,task} crates/server/migrations crates/wasm/src vendor/aidoku

New migrations are copied as they are, every one of them. Then write the new commit here, build the workspace, and
run Read's tests. A source from the fixtures in Sumidoku's repository (`crates/wasm/tests/fixtures`)
shows whether sources still run.

# sqlx-sqlite, with a change of Tubcal's

`sqlx-sqlite` is sqlx's SQLite half, 0.8.6 from crates.io (MIT or Apache-2.0). Sumidoku
is written for sqlx 0.8.

The change is `sqlx-sqlite.patch`, one line of its `Cargo.toml`: it takes the
`libsqlite3-sys` that Tubcal's rusqlite uses. One build can hold only one SQLite, and the
published version asks for an older one.

sqlx 0.9.1 allows it as it is, so once Sumidoku has moved to that, the folder and its line in
`[patch.crates-io]` can go. Until then, a new rusqlite may need the number in the patch
raised. Sumidoku's JavaScript engine (boa) also keeps the `icu_*` crates in `Cargo.lock` at 2.3.

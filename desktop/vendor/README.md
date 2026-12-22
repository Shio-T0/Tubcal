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

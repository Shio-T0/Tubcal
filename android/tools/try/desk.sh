#!/usr/bin/env bash
# desk.sh NAME: a debug desktop copy with folders of its own, on the hidden screen :77, following NAME.drive.
# Never without TUBCAL_DATA_DIR: a copy started in the checkout opens the real data/ there.
S=$PWD; N=$1; D=$S/desk-$N; mkdir -p "$D"/{state,cache,config,data/tubcal,run,mods}; chmod 700 "$D"/{run,data/tubcal}; : > "$S/$N.drive"
R=$(rustc --print sysroot)/lib/rustlib/x86_64-unknown-linux-gnu/lib
cd "$(dirname "$(readlink -f "$0")")/../../../desktop"
env -u DBUS_SESSION_BUS_ADDRESS -u WAYLAND_DISPLAY DISPLAY=:77 LD_LIBRARY_PATH=$R TUBCAL_DATA_DIR="$D/data/tubcal" XDG_STATE_HOME="$D/state" XDG_CACHE_HOME="$D/cache" XDG_CONFIG_HOME="$D/config" XDG_DATA_HOME="$D/data" XDG_RUNTIME_DIR="$D/run" RUST_BACKTRACE=${RUST_BACKTRACE:-1} LIBGL_ALWAYS_SOFTWARE=1 PULSE_SERVER=none TUBCAL_UPDATES=0 TUBCAL_DRIVE="$S/$N.drive" setsid nohup target/debug/tubcal-desktop > "$S/$N.log" 2>&1 &
echo $! > "$S/$N.pid"

#!/usr/bin/env bash
#
# Run the AppImage's smoke test (linux/smoke.sh) on other distributions, each in a
# container with a screen nobody sees: the oldest the build is for (AlmaLinux 8,
# glibc 2.28) up to the newest.
#
#   desktop/linux/distros.sh Tubcal-Linux.AppImage [distro…]
#   PARTS=build/stage/parts desktop/linux/distros.sh …    with a module too
#
# Distros: alma8 debian12 ubuntu22 ubuntu24 fedora leap arch (all by default).
# Needs Docker and /dev/fuse; each container gets FUSE (--device /dev/fuse,
# SYS_ADMIN), as a desktop has it.
set -euo pipefail

IMAGE=$(realpath "${1:?usage: distros.sh APPIMAGE [distro…]}")
shift
HERE=$(cd "$(dirname "$0")" && pwd)
[ $# -gt 0 ] || set -- alma8 debian12 ubuntu22 ubuntu24 fedora leap arch

# what a desktop has, and the test needs (xvfb-run, curl, pgrep)
APT="xvfb xauth libgl1-mesa-dri libegl1 libgl1 fuse3 curl ca-certificates procps libfontconfig1 \
libfreetype6 libfribidi0 libharfbuzz0b libpulse0 libxkbcommon0 libxkbcommon-x11-0 libx11-xcb1 \
libxcursor1 libxi6 libxrandr2"
apt_install="apt-get update -qq && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends $APT \
\$(apt-cache show libasound2t64 >/dev/null 2>&1 && echo libasound2t64 || echo libasound2) >/dev/null"
RPM="xorg-x11-server-Xvfb xorg-x11-xauth mesa-dri-drivers mesa-libEGL mesa-libGL fuse3 procps-ng \
fontconfig freetype fribidi harfbuzz alsa-lib pulseaudio-libs libxkbcommon libxkbcommon-x11 \
libX11-xcb libXcursor libXi libXrandr which util-linux"

declare -A FROM=(
  [alma8]=almalinux:8 [debian12]=debian:12 [ubuntu22]=ubuntu:22.04 [ubuntu24]=ubuntu:24.04
  [fedora]=fedora:latest [leap]=opensuse/leap:15.6 [arch]=archlinux:latest
)
declare -A SETUP=(
  [alma8]="dnf install -y -q $RPM >/dev/null"
  [debian12]="$apt_install"
  [ubuntu22]="$apt_install"
  [ubuntu24]="$apt_install"
  [fedora]="dnf install -y -q $RPM xvfb-run >/dev/null 2>&1 || dnf install -y -q $RPM >/dev/null"
  [leap]="zypper -q -n install --no-recommends xvfb-run xorg-x11-server-Xvfb xauth Mesa-dri Mesa-libEGL1 \
Mesa-libGL1 fuse3 procps curl fontconfig libfreetype6 libfribidi0 libharfbuzz0 libgio-2_0-0 libasound2 libpulse0 \
libxkbcommon0 libxkbcommon-x11-0 libX11-xcb1 libXcursor1 libXi6 libXrandr2 >/dev/null"
  [arch]="pacman -Syu --noconfirm -q xorg-server-xvfb xorg-xauth mesa fuse3 procps-ng curl fontconfig \
freetype2 fribidi harfbuzz alsa-lib libpulse libxkbcommon libxkbcommon-x11 libxcursor libxi libxrandr \
which >/dev/null 2>&1"
)

failed=()
for d in "$@"; do
  [ -n "${FROM[$d]:-}" ] || { echo "distros: no distro called $d" >&2; exit 2; }
  echo "── $d (${FROM[$d]})" >&2
  if docker run --rm --device /dev/fuse --cap-add SYS_ADMIN --security-opt apparmor=unconfined \
    ${PARTS:+-v "$(realpath "$PARTS"):/parts:ro"} \
    -v "$IMAGE:/app/Tubcal.AppImage:ro" -v "$HERE/smoke.sh:/smoke.sh:ro" "${FROM[$d]}" bash -c "
      set -e
      ${SETUP[$d]}
      echo \"glibc \$(getconf GNU_LIBC_VERSION | cut -d' ' -f2)\" >&2
      cp /app/Tubcal.AppImage /tmp/Tubcal.AppImage
      bash /smoke.sh /tmp/Tubcal.AppImage ${PARTS:+/parts}"; then
    :
  else
    failed+=("$d")
  fi
done
if [ ${#failed[@]} -gt 0 ]; then
  echo "distros: failed on ${failed[*]}" >&2
  exit 1
fi
echo "distros: passed on $*" >&2

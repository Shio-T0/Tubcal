#!/usr/bin/env bash
#
# Release Tubcal for Windows, macOS, Linux and Android: push the tag that GitHub
# builds and publishes them from.
#
#   desktop/release.sh            check, then tag desktop-v<version> and push the tag
#   desktop/release.sh --check    only check
#
# Before a release, write what changed in CHANGELOG.md, under "## <version> (date)": the
# release on GitHub shows it. Then raise `version` in desktop/Cargo.toml (and commit both): installed
# copies take a release only when its version is higher than their own. The tag
# points at HEAD, which has to be committed and pushed, so the source of every
# published installer is on GitHub (GPL-3.0).
#
# The workflow .github/workflows/desktop.yml then builds on GitHub's Windows, Mac
# and Linux machines, checks the backend on each, and publishes release
# desktop-v<version> once all four have built: Tubcal-Setup.exe, Tubcal-Mac.pkg,
# Tubcal-Linux.AppImage and Tubcal-Android.apk for new installs, and the packages
# installed copies update from. The Android app is signed with the key in the
# repository's secrets (android/tools/key.sh). It takes about half an hour (an hour when linux/libmpv.sh changed);
# follow it with
#   gh run watch
#
# To try a build without releasing, push the commit to a branch named
# desktop-ci/<anything>: the same workflow builds and checks them all and keeps
# what it made as the run's artifacts.
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
cd "$ROOT"

CHECK=0
case ${1:-} in
  --check) CHECK=1 ;;
  -h|--help) sed -n '3,26p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
  "") ;;
  *) echo "release.sh: unknown option $1" >&2; exit 2 ;;
esac

die() { echo "release.sh: $*" >&2; exit 1; }

version=$(sed -n 's/^version = "\(.*\)"$/\1/p' desktop/Cargo.toml | head -1)
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || die "desktop/Cargo.toml's version ($version) isn't plain x.y.z"
tag=desktop-v$version

# the release on GitHub says what changed
desktop/changes.sh "$version" >/dev/null || die "write what changed in $version in CHANGELOG.md first"

# The workflow builds with --locked, so the lock file has to agree with Cargo.toml,
# its version included (cargo build in desktop/ brings it up to date).
if ! out=$(cd desktop && cargo metadata --locked --format-version 1 2>&1 >/dev/null); then
  die "desktop/Cargo.lock doesn't match desktop/Cargo.toml: run cargo build in desktop/ and commit the lock file
$out"
fi

# The workflow builds the release profile, where debug-only code (devtools) is
# left out; a debug build here wouldn't show a call into it.
echo "Checking a release build..."
if ! out=$(cd desktop && cargo check --release --locked --quiet 2>&1); then
  die "the release build doesn't compile:
$out"
fi

[ -z "$(git status --porcelain)" ] || die "commit or stash your changes first: the release is built from HEAD"
branch=$(git rev-parse --abbrev-ref HEAD)
git fetch -q origin
git merge-base --is-ancestor HEAD "origin/$branch" 2>/dev/null ||
  die "push $branch first: GitHub builds the release from HEAD ($(git rev-parse --short HEAD))"
git rev-parse -q --verify "refs/tags/$tag" >/dev/null && die "$tag exists already: raise the version in desktop/Cargo.toml"
git ls-remote --exit-code --tags origin "refs/tags/$tag" >/dev/null 2>&1 && die "$tag is on GitHub already"

# installed copies only move up
last=$(git ls-remote --tags origin 'refs/tags/desktop-v*' | sed -n 's|.*refs/tags/desktop-v\([0-9.]*\)$|\1|p' | sort -V | tail -1)
if [ -n "$last" ] && [ "$(printf '%s\n%s\n' "$last" "$version" | sort -V | tail -1)" != "$version" ]; then
  die "$version isn't higher than the last release, $last"
fi

echo "Tubcal desktop $version, from $(git rev-parse --short HEAD) on $branch (last release: ${last:-none})."
[ $CHECK = 1 ] && exit 0
git tag -a "$tag" -m "Tubcal desktop $version"
git push origin "$tag"
echo "Pushed $tag. GitHub builds and publishes it now: gh run watch"

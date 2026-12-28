#!/usr/bin/env bash
#
# The key Tubcal for Android is signed with. A phone takes an update only when it's
# signed with the same key as the copy it has, so there is one, for good: losing it
# means everybody has to take Tubcal off and install it again.
#
#   tools/key.sh make      make it, once, in ~/.local/share/tubcal-android-key
#   tools/key.sh github    give it to GitHub as two secrets of the repository, which only
#                          the release workflow reads (gh has to be signed in)
#   tools/key.sh show      its fingerprint, and where it is
#
# Keep a copy of that folder somewhere safe.
set -euo pipefail

dir=${TUBCAL_KEY_DIR:-${XDG_DATA_HOME:-$HOME/.local/share}/tubcal-android-key}
store=$dir/tubcal.keystore
word=$dir/password

there() { [ -f "$store" ] && [ -f "$word" ] || { echo "There's no key in $dir yet: tools/key.sh make" >&2; exit 1; }; }

case ${1:-} in
  make)
    [ ! -e "$store" ] || { echo "There's a key already, in $dir. It stays." >&2; exit 1; }
    umask 077
    mkdir -p "$dir"
    openssl rand -hex 32 > "$word"
    # nobody's name is in it: a certificate can be read by anybody with the APK
    keytool -genkeypair -keystore "$store" -storetype PKCS12 -alias tubcal \
      -keyalg RSA -keysize 4096 -validity 36500 -dname "CN=Tubcal" -storepass:file "$word" 2>/dev/null
    echo "Made in $dir. Keep a copy of that folder somewhere safe."
    "$0" show ;;
  github)
    there
    base64 -w0 "$store" | gh secret set TUBCAL_ANDROID_KEY
    tr -d '\n' < "$word" | gh secret set TUBCAL_ANDROID_KEY_PASSWORD
    echo "GitHub has it now, as TUBCAL_ANDROID_KEY and TUBCAL_ANDROID_KEY_PASSWORD." ;;
  show)
    there
    echo "$store"
    keytool -list -v -keystore "$store" -storepass:file "$word" -alias tubcal | sed -n 's/^[[:space:]]*SHA256: /SHA-256 /p' ;;
  *) sed -n '3,14p' "$0" | sed 's/^# \{0,1\}//'; exit 2 ;;
esac

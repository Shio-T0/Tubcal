#!/usr/bin/env bash
# rel.sh OUT: the shrunk release app for ABI, gathered into OUT; signed when TUBCAL_KEYSTORE is set
ABI=${ABI:-x86_64}; o=$(realpath -m "$1"); cd "$(dirname "$(readlink -f "$0")")/../.."
./gradlew assembleRelease -Ptubcal.release=true -Ptubcal.abis=$ABI > "$o.gradle.log" 2>&1 || { grep -nE "FAILED|ERROR|^e:|error(\[|:)|What went" -A4 "$o.gradle.log" | cut -c1-300 | head -40; echo "NOT BUILT"; exit 1; }
rm -rf "$o"; python3 tools/bundle.py release "$o"

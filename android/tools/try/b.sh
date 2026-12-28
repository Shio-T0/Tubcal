#!/usr/bin/env bash
# b.sh: builds the debug app for ABI and installs it with every module on DEV
ABI=${ABI:-x86_64}; DEV=${DEV:-emulator-5580}; cd "$(dirname "$(readlink -f "$0")")/../.."
set -o pipefail
./gradlew assembleDebug -q -Ptubcal.abis=$ABI 2>&1 | grep -E "^e:|What went|error|FAILED|panicked|^ +-->|warning: unused" | head -40
[ "${PIPESTATUS[0]}" = 0 ] || { echo "NOT BUILT, nothing installed"; exit 1; }
ANDROID_SERIAL=$DEV PATH=$PATH:~/Android/Sdk/platform-tools tools/put.sh "$@" 2>&1 | tail -3

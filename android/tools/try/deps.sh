#!/usr/bin/env bash
# deps.sh: libraries a module would pack in another version than the app has (a release doesn't build then).
# What it finds goes among the constraints in app/build.gradle.kts, in the newer version.
H=$(dirname "$(readlink -f "$0")"); cd "$H/../.."; o=$(mktemp -d); trap 'rm -r "$o"' EXIT
for r in app $(ls rooms parts | grep -v ':' | grep .); do ./gradlew -q :$r:dependencies --configuration releaseRuntimeClasspath > "$o/$r.txt" 2>&1; done
python3 -I "$H/deps.py" "$o"

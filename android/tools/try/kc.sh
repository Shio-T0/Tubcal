#!/usr/bin/env bash
# kc.sh MODULE: compiles a module's Kotlin and shows the errors
cd "$(dirname "$(readlink -f "$0")")/../.."
timeout 115 ./gradlew :$1:compileDebugKotlin -q -Ptubcal.abis=x86_64 2>&1 | grep -E "^e:|What went" | sed -E 's#file://.*/kotlin/tubcal/##' | cut -c1-230 | head -50

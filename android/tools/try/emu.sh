#!/usr/bin/env bash
# emu.sh: an emulator without a window (AVD, on port 5580), up and with the app that's built on it
D=$(dirname "$(readlink -f "$0")")
if ! timeout 5 $D/e.sh shell true 2>/dev/null; then
  # swiftshader dies on some of Tubcal's pages; swangle draws them
  setsid nohup ~/Android/Sdk/emulator/emulator -avd ${AVD:-shou_test} -no-window -read-only -no-audio -no-boot-anim -no-snapshot-save -gpu ${GPU:-swangle_indirect} -port 5580 > emu.log 2>&1 &
  echo $! > emu.pid
  for i in $(seq 50); do [ "$(timeout 5 $D/e.sh shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')" = 1 ] && break; sleep 1.5; done
fi
(cd $D/../.. && ANDROID_SERIAL=emulator-5580 PATH=$PATH:~/Android/Sdk/platform-tools timeout 70 tools/put.sh 2>&1 | tail -1)
$D/e.sh shell pm grant io.github.shio_t0.tubcal.debug android.permission.POST_NOTIFICATIONS

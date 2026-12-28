#!/usr/bin/env bash
# screen.sh: the hidden screen :77 for desk.sh, from the image linux/ builds
docker run -d --rm --name tubcal-xvfb --network none -v /tmp/.X11-unix:/tmp/.X11-unix --entrypoint Xvfb ${IMAGE:-tubcal-run:latest} :77 -screen 0 1400x1000x24 -ac -nolisten tcp

import { useEffect, useLayoutEffect, useRef } from 'react';
import { useLocation } from 'react-router-dom';

// The browser's Back minimizes an expanded video instead of leaving the page
// under it. While a video is expanded there is one extra history entry on top
// (same address, marked); Back takes it off and the video goes to the corner.
// Minimizing any other way (Esc, the buttons, the video ending) takes the entry
// off again. A link in the player that opens another page replaces the entry
// (`fromPlayer()`); one left under a page anyway is stepped past by Back.
const ENTRY = 'tubcalPlayer';
const onEntry = () => !!window.history.state?.[ENTRY];
let goingBack = false; // our own history.back(), taking the entry off

function putEntry() {
  if (goingBack || onEntry()) return;
  window.history.pushState({ ...window.history.state, [ENTRY]: 1 }, '');
}

/** navigate() options for a link inside the expanded player: the new page
 *  takes the player's entry's place instead of going on top of it. */
export function fromPlayer() {
  return { replace: onEntry() };
}

export default function useBackMinimizes(expanded, minimize) {
  const { key } = useLocation();
  // Set before passive effects' cleanups run, so they see the new value.
  const live = useRef(expanded);
  useLayoutEffect(() => { live.current = expanded; }, [expanded]);

  // An entry on top while expanded, also after a page change under the video.
  useEffect(() => { if (expanded) putEntry(); }, [expanded, key]);

  // Minimized some other way: take the entry off.
  useEffect(() => {
    if (!expanded) return undefined;
    return () => {
      if (live.current || goingBack || !onEntry()) return;
      goingBack = true;
      window.history.back();
    };
  }, [expanded]);

  useEffect(() => {
    // Reloaded while a video was expanded: the entry outlived it.
    if (!live.current && !goingBack && onEntry()) {
      goingBack = true;
      window.history.back();
    }
    const onPop = () => {
      if (goingBack) {
        goingBack = false;
        if (live.current) putEntry(); // the next video opened meanwhile
      } else if (live.current && !onEntry()) {
        if (document.fullscreenElement) document.exitFullscreen?.().catch(() => {});
        minimize();
      } else if (!live.current && onEntry()) {
        window.history.back(); // left under a page opened from the player
      }
    };
    window.addEventListener('popstate', onPop);
    return () => window.removeEventListener('popstate', onPop);
  }, [minimize]);
}

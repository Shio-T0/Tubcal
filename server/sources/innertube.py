"""YouTube's own InnerTube API — search without a key and without a middleman.

Invidious was the only way the app could see *outside* your subscriptions, but
the public instances have collapsed: they now answer search with 401/403/429
almost everywhere (the whole "signal lost — All Invidious instances failed"
class of error), and even a healthy one costs a probe through several dead ones
first.

InnerTube is the JSON API youtube.com's own web player talks to. A single
unauthenticated POST with the WEB client context returns a full page of results
in well under a second — no API key, no third party, no rate-limit budget shared
with every other user of a public instance. That makes it both the fix and the
fast path; Invidious stays behind it as a fallback (see `youtube.search`).

Pagination is by continuation token rather than page number: each response
carries exactly one `continuationItemRenderer` holding the token for the next
slice.

`related()` reads the same API's `next` endpoint, which the watch page uses for
the column of videos beside the player.
"""

import hashlib
import re
import time

from .. import cache, config, httpc

_ENDPOINT = "https://www.youtube.com/youtubei/v1/search"
_NEXT_ENDPOINT = "https://www.youtube.com/youtubei/v1/next"

# A video id as YouTube writes them. Anything else in a response is dropped.
_VIDEO_ID = re.compile(r"[A-Za-z0-9_-]{11}")

# The web client's own identity. InnerTube rejects a request with no client
# context; the version only has to be plausible, not current.
_CLIENT_NAME = "WEB"
_CLIENT_VERSION = "2.20240401.00.00"

# Base64 protobuf for "filter: type=video" — the same value the site sends when
# you tick the Video filter. Without it, results interleave channels, playlists
# and shelves we'd only throw away.
_PARAMS_VIDEO = "EgIQAQ=="


def _context():
    return {
        "client": {
            "clientName": _CLIENT_NAME,
            "clientVersion": _CLIENT_VERSION,
            "hl": "en",
            "gl": "US",
        }
    }


def _call(body, endpoint=_ENDPOINT):
    resp = httpc.post(
        endpoint,
        json=body,
        timeout=15,
        # Search is an anonymous read and must stay that way: the shared session's
        # jar picks up YouTube's visitor cookies from channel-page scrapes, and
        # sending those would let Google join your queries to everything else the
        # app fetches. No cookies out, none stored.
        anonymous=True,
        headers={
            "Content-Type": "application/json",
            "Accept-Language": "en-US,en;q=0.9",
            "Origin": "https://www.youtube.com",
            "Referer": "https://www.youtube.com/",
            "X-Youtube-Client-Name": "1",
            "X-Youtube-Client-Version": _CLIENT_VERSION,
        },
    )
    return resp.json()


def _find_all(node, key, out):
    """Collect every value stored under `key` anywhere in the response tree.

    InnerTube nests results differently depending on which shelves YouTube
    decides to inject (ads, "people also watched", chips), so walking for the
    renderer by name is far more durable than following a fixed path.
    """
    if isinstance(node, dict):
        for k, v in node.items():
            if k == key:
                out.append(v)
            else:
                _find_all(v, key, out)
    elif isinstance(node, list):
        for v in node:
            _find_all(v, key, out)
    return out


def _text(node):
    """InnerTube text comes as either {simpleText} or {runs:[{text}, …]}."""
    if not isinstance(node, dict):
        return ""
    if "simpleText" in node:
        return node["simpleText"] or ""
    return "".join(r.get("text", "") for r in node.get("runs") or [])


_REL_UNITS = {
    "second": 1,
    "minute": 60,
    "hour": 3600,
    "day": 86400,
    "week": 604800,
    "month": 2629800,     # average month
    "year": 31557600,     # average year
}
_REL_RE = re.compile(r"(\d+)\s+(second|minute|hour|day|week|month|year)s?\s+ago")


def _published_epoch(text):
    """"3 days ago" / "Streamed 2 years ago" → approximate epoch seconds.

    InnerTube only ever gives a relative string here; the exact timestamp would
    cost a per-video request. Every consumer of `published_at` in the app sorts
    or renders it as "x ago", so the approximation is lossless in practice.
    """
    m = _REL_RE.search(text or "")
    if not m:
        return 0
    return int(time.time() - int(m.group(1)) * _REL_UNITS[m.group(2)])


def _duration_secs(text):
    """"32:16" / "1:02:03" → seconds. Live items have no length text."""
    parts = (text or "").strip().split(":")
    if not parts or not all(p.isdigit() for p in parts):
        return None
    secs = 0
    for p in parts:
        secs = secs * 60 + int(p)
    return secs


def _view_count(node):
    """"862,559 views" → 862559. Live items read "3 watching" — not a view
    count, so those come back as None rather than a misleading number."""
    text = _text(node)
    if not text or "watching" in text:
        return None
    digits = re.sub(r"[^\d]", "", text.split("view")[0])
    return int(digits) if digits else None


def _normalize(v):
    """One `videoRenderer` → the app's shared item shape (identical to the one
    `invidious._normalize` produces, so nothing downstream can tell them apart)."""
    video_id = v.get("videoId")
    if not video_id:
        return None

    byline = v.get("longBylineText") or v.get("ownerText") or {}
    channel_id = None
    for run in byline.get("runs") or []:
        browse = (run.get("navigationEndpoint") or {}).get("browseEndpoint") or {}
        if browse.get("browseId"):
            channel_id = browse["browseId"]
            break

    is_live = any(
        (b.get("metadataBadgeRenderer") or {}).get("style") == "BADGE_STYLE_TYPE_LIVE_NOW"
        for b in v.get("badges") or []
    )

    description = ""
    for snip in v.get("detailedMetadataSnippets") or []:
        description = _text(snip.get("snippetText"))
        if description:
            break

    author = _text(byline)
    views = _view_count(v.get("viewCountText"))
    item = {
        "id": f"yt:{video_id}",
        "platform": "youtube",
        "title": _text(v.get("title")),
        "url": f"https://www.youtube.com/watch?v={video_id}",
        # YouTube's own CDN, same as the Invidious path — never the search
        # response's signed thumbnail URLs, which expire.
        "thumbnail": f"https://i.ytimg.com/vi/{video_id}/hqdefault.jpg",
        "author": author,
        "source": author,
        "published_at": _published_epoch(_text(v.get("publishedTimeText"))),
        "score": views,
        "comments_count": None,
        "extra": {
            "video_id": video_id,
            "channel_id": channel_id,
            "description": description[:300],
            "length_seconds": _duration_secs(_text(v.get("lengthText"))),
            "view_count": views,
        },
    }
    if is_live:
        item["extra"]["live_status"] = "is_live"
    return item


def _next_token(data):
    """The one continuation token that means "next page of results"."""
    for cir in _find_all(data, "continuationItemRenderer", []):
        token = (
            ((cir.get("continuationEndpoint") or {}).get("continuationCommand") or {})
            .get("token")
        )
        if token:
            return token
    return None


def _is_results_page(data, continuation):
    """Did YouTube actually hand us a search-results page?

    This is the difference between "your query has no matches" and "we got
    served something we can't read" (a consent wall, an experiment, an error
    envelope). Both produce zero videos, but only the second should fall back to
    Invidious — a real no-results query must not go on to grind through every
    dead public instance just to report the same emptiness slowly.
    """
    if continuation:
        # A continuation response is an append action; when results run out it
        # legitimately appends nothing.
        return bool(_find_all(data, "appendContinuationItemsAction", []))
    return bool(_find_all(data, "twoColumnSearchResultsRenderer", []))


def _fetch(query, continuation):
    if continuation:
        data = _call({"context": _context(), "continuation": continuation})
    else:
        data = _call({"context": _context(), "query": query, "params": _PARAMS_VIDEO})

    items = []
    for v in _find_all(data, "videoRenderer", []):
        n = _normalize(v)
        if n:
            items.append(n)
    if not items and not _is_results_page(data, continuation):
        raise RuntimeError("unreadable InnerTube search response")
    return {"items": items, "continuation": _next_token(data)}


def search(query, continuation=None):
    """One page of YouTube-wide video search.

    Returns `{items, continuation, has_more}`; pass the returned `continuation`
    back to get the next page. Raises on failure so callers can fall back.
    """
    q = (query or "").strip()
    if not q:
        return {"items": [], "continuation": None, "has_more": False}

    if continuation:
        key = "yt:it:search:cont:" + hashlib.sha1(continuation.encode()).hexdigest()[:16]
    else:
        key = f"yt:it:search:{q.lower()}"

    def fetch():
        payload = _fetch(q, continuation)
        # An empty page is cached only briefly: it's a real "no matches" as far
        # as we can tell, but not worth pinning for a quarter-hour if it wasn't.
        ttl = config.TTL_YT_SEARCH if payload["items"] else config.TTL_YT_SEARCH_EMPTY
        return payload, ttl

    payload = cache.cached_dynamic(key, fetch)
    return {
        "items": payload["items"],
        "continuation": payload.get("continuation"),
        "has_more": bool(payload.get("continuation")),
        "stale": False,
    }


# ── related videos ───────────────────────────────────────────────────────────

_SCALE = {"thousand": 1_000, "million": 1_000_000, "billion": 1_000_000_000}
_SPOKEN_RE = re.compile(r"([\d.,]+)\s*(thousand|million|billion)?\s+views?")


def _spoken_views(label):
    """"23 million views" / "1,234 views" → a number; "No views" → 0. The page
    writes the short form ("23M") and gives the spoken one for screen readers,
    which is the easier to read back. A live "watching" count is not views."""
    text = (label or "").lower()
    if not text or "watching" in text:
        return None
    if text.startswith("no view"):
        return 0
    m = _SPOKEN_RE.search(text)
    if not m:
        return None
    try:
        n = float(m.group(1).replace(",", ""))
    except ValueError:
        return None
    return int(n * _SCALE.get(m.group(2) or "", 1))


def _lockup(lv):
    """One `lockupViewModel` (the watch page's related list since 2025) → the
    app's item shape. Playlists, mixes and anything else that isn't one video
    are dropped."""
    if lv.get("contentType") != "LOCKUP_CONTENT_TYPE_VIDEO":
        return None
    video_id = lv.get("contentId") or ""
    if not _VIDEO_ID.fullmatch(video_id):
        return None
    md = (lv.get("metadata") or {}).get("lockupMetadataViewModel") or {}
    title = ((md.get("title") or {}).get("content") or "").strip()
    if not title:
        return None

    rows = (((md.get("metadata") or {}).get("contentMetadataViewModel") or {}).get("metadataRows")) or []
    parts = [
        [p for p in (r.get("metadataParts") or []) if isinstance(p, dict)]
        for r in rows
        if isinstance(r, dict)
    ]
    author = ""
    if parts and parts[0]:
        author = ((parts[0][0].get("text") or {}).get("content") or "").strip()
    views, published, watching = None, 0, False
    for row in parts[1:]:
        for p in row:
            label = p.get("accessibilityLabel") or (p.get("text") or {}).get("content") or ""
            if "watching" in label.lower():
                watching = True
            elif "view" in label.lower() and views is None:
                views = _spoken_views(label)
            elif "ago" in label and not published:
                published = _published_epoch(label)

    channel_id = None
    for browse in _find_all(md, "browseEndpoint", []):
        bid = (browse or {}).get("browseId") or ""
        if bid.startswith("UC"):
            channel_id = bid
            break

    length, live = None, watching
    image = (lv.get("contentImage") or {}).get("thumbnailViewModel") or {}
    for badge in _find_all(image.get("overlays") or [], "thumbnailBadgeViewModel", []):
        text = (badge or {}).get("text") or ""
        style = (badge or {}).get("badgeStyle") or ""
        if "LIVE" in style or text.strip().upper() == "LIVE":
            live = True
        elif length is None:
            length = _duration_secs(text)

    item = {
        "id": f"yt:{video_id}",
        "platform": "youtube",
        "title": title,
        "url": f"https://www.youtube.com/watch?v={video_id}",
        "thumbnail": f"https://i.ytimg.com/vi/{video_id}/hqdefault.jpg",
        "author": author,
        "source": author,
        "published_at": published,
        "score": views,
        "comments_count": None,
        "extra": {
            "video_id": video_id,
            "channel_id": channel_id,
            "description": "",
            "length_seconds": length,
            "view_count": views,
        },
    }
    if live:
        item["extra"]["live_status"] = "is_live"
    return item


def _related_items(nodes):
    """Videos out of a list of related-column entries, in order, with the token
    for the next slice (the list's last entry, when there is more)."""
    items, token = [], None
    flat = []
    for node in nodes or []:
        # with the chips over the column ("All", "From …"), the list sits in a section
        section = node.get("itemSectionRenderer") if isinstance(node, dict) else None
        if isinstance(section, dict):
            flat.extend(section.get("contents") or [])
        else:
            flat.append(node)
    for node in flat:
        if not isinstance(node, dict):
            continue
        if "lockupViewModel" in node:
            n = _lockup(node["lockupViewModel"] or {})
        elif "compactVideoRenderer" in node:
            # the older shape, still served to some clients
            n = _normalize(node["compactVideoRenderer"] or {})
            if n and not _VIDEO_ID.fullmatch(n["extra"]["video_id"]):
                n = None
        else:
            if "continuationItemRenderer" in node:
                token = _next_token(node) or token
            continue
        if n:
            items.append(n)
    return items, token


def _related_fetch(video_id, continuation):
    if continuation:
        data = _call({"context": _context(), "continuation": continuation}, _NEXT_ENDPOINT)
        actions = _find_all(data.get("onResponseReceivedEndpoints") or [], "appendContinuationItemsAction", [])
        if not actions:
            raise RuntimeError("unreadable InnerTube related response")
        nodes = []
        for a in actions:
            nodes.extend((a or {}).get("continuationItems") or [])
    else:
        data = _call({"context": _context(), "videoId": video_id}, _NEXT_ENDPOINT)
        lists = _find_all(data, "secondaryResults", [])
        nodes = []
        for sr in lists:
            # the column sometimes nests its list one level down
            inner = (sr or {}).get("secondaryResults") or sr or {}
            nodes.extend(inner.get("results") or [])
        if not nodes:
            if not _find_all(data, "twoColumnWatchNextResults", []):
                raise RuntimeError("unreadable InnerTube related response")
    items, token = _related_items(nodes)
    seen, out = {video_id}, []
    for it in items:
        vid = it["extra"]["video_id"]
        if vid not in seen:
            seen.add(vid)
            out.append(it)
    return {"items": out, "continuation": token}


def related(video_id, continuation=None):
    """The videos YouTube shows beside this one, about 20 a slice.

    Returns `{items, continuation, has_more}`; pass `continuation` back for the
    next slice. Raises on failure so the caller can fall back."""
    if not _VIDEO_ID.fullmatch(video_id or ""):
        raise ValueError("not a video id")
    if continuation:
        key = "yt:it:related:cont:" + hashlib.sha1(continuation.encode()).hexdigest()[:16]
    else:
        key = f"yt:it:related:{video_id}"

    def fetch():
        payload = _related_fetch(video_id, continuation)
        ttl = config.TTL_YT_RELATED if payload["items"] else config.TTL_YT_SEARCH_EMPTY
        return payload, ttl

    payload = cache.cached_dynamic(key, fetch)
    return {
        "items": payload["items"],
        "continuation": payload.get("continuation"),
        "has_more": bool(payload.get("continuation")),
    }

"""The videos YouTube shows beside one: InnerTube's watch-next column, read back
into the app's item shape, with Invidious behind it.

The network edge (`innertube._call`, `invidious.recommended`) is monkeypatched,
so nothing here touches YouTube. The shapes are trimmed from a real response
(2026-12): the column is a list of `lockupViewModel`s ending in a
`continuationItemRenderer`.
"""

import pytest

from server import cache
from server.sources import innertube, invidious, youtube

CHANNEL = "UC" + "c" * 22


def _lockup(video_id, title="A video", author="Someone", views="23 million views",
            age="9 years ago", badge="23:57", kind="LOCKUP_CONTENT_TYPE_VIDEO", live=False):
    second = []
    if views:
        second.append({"text": {"content": "23M"}, "accessibilityLabel": views})
    if age:
        second.append({"text": {"content": "9y ago"}, "accessibilityLabel": age})
    badge_vm = {"text": badge, "badgeStyle": "THUMBNAIL_OVERLAY_BADGE_STYLE_DEFAULT"}
    if live:
        badge_vm = {"text": "LIVE", "badgeStyle": "THUMBNAIL_OVERLAY_BADGE_STYLE_LIVE"}
    return {
        "lockupViewModel": {
            "contentId": video_id,
            "contentType": kind,
            "contentImage": {
                "thumbnailViewModel": {
                    "image": {"sources": [{"url": f"https://i.ytimg.com/vi/{video_id}/hqdefault.jpg?sqp=x"}]},
                    "overlays": [{"thumbnailBottomOverlayViewModel": {"badges": [{"thumbnailBadgeViewModel": badge_vm}]}}],
                }
            },
            "metadata": {
                "lockupMetadataViewModel": {
                    "title": {"content": title},
                    "image": {
                        "decoratedAvatarViewModel": {
                            "rendererContext": {"commandContext": {"onTap": {"innertubeCommand": {
                                "browseEndpoint": {"browseId": CHANNEL, "canonicalBaseUrl": "/@someone"}
                            }}}}
                        }
                    },
                    "metadata": {
                        "contentMetadataViewModel": {
                            "metadataRows": [
                                {"metadataParts": [{"text": {"content": author}}]},
                                {"metadataParts": second},
                            ]
                        }
                    },
                }
            },
        }
    }


def _more(token):
    return {"continuationItemRenderer": {"continuationEndpoint": {"continuationCommand": {"token": token}}}}


def _watch_page(results):
    return {
        "contents": {
            "twoColumnWatchNextResults": {
                "results": {"results": {"contents": []}},
                "secondaryResults": {"secondaryResults": {"results": results}},
            }
        }
    }


def _appended(items):
    return {"onResponseReceivedEndpoints": [{"appendContinuationItemsAction": {"continuationItems": items}}]}


@pytest.fixture(autouse=True)
def _clean_cache(tmp_path, monkeypatch):
    from server import config, db

    monkeypatch.setattr(config, "DATA_DIR", tmp_path)
    monkeypatch.setattr(config, "DB_PATH", tmp_path / "test.db")
    db.init_db()
    cache.invalidate("yt:")
    yield
    cache.invalidate("yt:")


def _answer(monkeypatch, response):
    calls = []

    def fake(body, endpoint=innertube._ENDPOINT):
        calls.append((endpoint, body))
        return response(body) if callable(response) else response

    monkeypatch.setattr(innertube, "_call", fake)
    return calls


# ── reading the column ──────────────────────────────────────────────────────

def test_a_lockup_reads_as_the_shared_item_shape(monkeypatch):
    calls = _answer(monkeypatch, _watch_page([_lockup("vE57fPUAQh0", "The Good Dinosaur", "Hinl"), _more("TOKEN")]))
    out = innertube.related("aqz-KE-bpKQ")
    assert calls[0][0].endswith("/youtubei/v1/next")
    assert calls[0][1]["videoId"] == "aqz-KE-bpKQ"
    (item,) = out["items"]
    assert item["id"] == "yt:vE57fPUAQh0"
    assert item["title"] == "The Good Dinosaur"
    assert item["author"] == item["source"] == "Hinl"
    # YouTube's own CDN, never the response's signed thumbnail address
    assert item["thumbnail"] == "https://i.ytimg.com/vi/vE57fPUAQh0/hqdefault.jpg"
    assert item["extra"]["channel_id"] == CHANNEL
    assert item["extra"]["length_seconds"] == 23 * 60 + 57
    assert item["extra"]["view_count"] == 23_000_000
    assert item["published_at"] > 0
    assert "live_status" not in item["extra"]
    assert out["continuation"] == "TOKEN" and out["has_more"]
    # same keys as search results, so the player can't tell them apart
    search_item = innertube._normalize({"videoId": "abcdefghijk", "title": {"simpleText": "x"}})
    assert set(item) == set(search_item)
    assert set(item["extra"]) == set(search_item["extra"])


def test_a_live_stream_is_marked_live_with_no_views(monkeypatch):
    _answer(monkeypatch, _watch_page([_lockup("jfKfPfyJRdk", views="3.2 thousand watching", live=True)]))
    (item,) = innertube.related("aqz-KE-bpKQ")["items"]
    assert item["extra"]["live_status"] == "is_live"
    assert item["extra"]["view_count"] is None
    assert item["extra"]["length_seconds"] is None


def test_only_single_videos_and_never_the_one_playing(monkeypatch):
    _answer(monkeypatch, _watch_page([
        _lockup("aqz-KE-bpKQ"),                                      # the video itself
        _lockup("PLAYLIST001", kind="LOCKUP_CONTENT_TYPE_PLAYLIST"),
        _lockup("bad id!"),                                          # not a video id
        _lockup("vE57fPUAQh0"),
        _lockup("vE57fPUAQh0"),                                      # twice
        {"reelShelfRenderer": {"items": []}},                        # Shorts
    ]))
    out = innertube.related("aqz-KE-bpKQ")
    assert [i["id"] for i in out["items"]] == ["yt:vE57fPUAQh0"]
    assert out["continuation"] is None and not out["has_more"]


def test_the_column_inside_a_section_under_chips(monkeypatch):
    _answer(monkeypatch, _watch_page([
        {"relatedChipCloudRenderer": {}},
        {"itemSectionRenderer": {"contents": [_lockup("vE57fPUAQh0"), _more("T2")]}},
    ]))
    out = innertube.related("aqz-KE-bpKQ")
    assert [i["id"] for i in out["items"]] == ["yt:vE57fPUAQh0"]
    assert out["continuation"] == "T2"


def test_the_next_slice_comes_by_its_token(monkeypatch):
    calls = _answer(monkeypatch, _appended([_lockup("xOXolSQcEb4"), _more("T3")]))
    out = innertube.related("aqz-KE-bpKQ", "T2")
    assert calls[0][1]["continuation"] == "T2" and "videoId" not in calls[0][1]
    assert [i["id"] for i in out["items"]] == ["yt:xOXolSQcEb4"]
    assert out["continuation"] == "T3"


@pytest.mark.parametrize("label,n", [
    ("23 million views", 23_000_000),
    ("4.5 million views", 4_500_000),
    ("328 thousand views", 328_000),
    ("1.2 billion views", 1_200_000_000),
    ("1,234 views", 1234),
    ("1 view", 1),
    ("No views", 0),
    ("3 watching", None),
    ("", None),
])
def test_spoken_view_counts(label, n):
    assert innertube._spoken_views(label) == n


def test_a_bad_id_never_reaches_youtube(monkeypatch):
    calls = _answer(monkeypatch, _watch_page([]))
    with pytest.raises(ValueError):
        innertube.related("../../etc")
    assert calls == []


# ── falling back ────────────────────────────────────────────────────────────

def test_an_unreadable_page_falls_back_to_invidious(monkeypatch):
    _answer(monkeypatch, {"error": "consent"})
    rec = [{"id": "yt:xOXolSQcEb4", "extra": {"video_id": "xOXolSQcEb4"}},
           {"id": "yt:aqz-KE-bpKQ", "extra": {"video_id": "aqz-KE-bpKQ"}}]
    monkeypatch.setattr(invidious, "recommended", lambda vid: rec)
    out = youtube.related("aqz-KE-bpKQ")
    assert [i["id"] for i in out["items"]] == ["yt:xOXolSQcEb4"]
    assert out["continuation"] is None and not out["has_more"]


def test_an_empty_column_is_an_answer_not_a_failure(monkeypatch):
    _answer(monkeypatch, _watch_page([]))
    monkeypatch.setattr(invidious, "recommended", lambda vid: pytest.fail("no fallback for a real empty column"))
    assert youtube.related("aqz-KE-bpKQ")["items"] == []


def test_when_both_fail_the_error_shows(monkeypatch):
    _answer(monkeypatch, {"error": "consent"})
    monkeypatch.setattr(invidious, "recommended", lambda vid: [])
    with pytest.raises(RuntimeError):
        youtube.related("aqz-KE-bpKQ")


def test_a_failed_next_slice_does_not_fall_back(monkeypatch):
    _answer(monkeypatch, {"nothing": True})
    monkeypatch.setattr(invidious, "recommended", lambda vid: pytest.fail("Invidious has no further slices"))
    with pytest.raises(RuntimeError):
        youtube.related("aqz-KE-bpKQ", "T2")


def test_a_slice_is_cached(monkeypatch):
    calls = _answer(monkeypatch, _watch_page([_lockup("vE57fPUAQh0")]))
    innertube.related("aqz-KE-bpKQ")
    innertube.related("aqz-KE-bpKQ")
    assert len(calls) == 1


# ── the endpoint ────────────────────────────────────────────────────────────

def test_the_endpoint(client, monkeypatch):
    _answer(monkeypatch, _watch_page([_lockup("vE57fPUAQh0"), _more("T2")]))
    r = client.get("/api/youtube/related/aqz-KE-bpKQ")
    assert r.status_code == 200
    data = r.get_json()["data"]
    assert [i["id"] for i in data["items"]] == ["yt:vE57fPUAQh0"]
    assert data["continuation"] == "T2" and data["has_more"]


def test_the_endpoint_wants_a_video_id(client):
    r = client.get("/api/youtube/related/not-an-id")
    assert r.status_code == 400
    assert r.get_json()["ok"] is False

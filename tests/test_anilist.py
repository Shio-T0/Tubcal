"""The Anime room's pure logic: filter building, the franchise guide, the sequel
radar, list statistics, taste comparison, notifications, review rules — plus the
batch cache and the API's auth/validation edges. The AniList network is never
touched; the I/O wrappers are monkeypatched where a route is exercised."""

import datetime
from collections import OrderedDict

import pytest

from server import cache
from server.sources import anilist


# ── the finder's filter mapping ──────────────────────────────────────────────

def _filter(**f):
    decl, args, v = anilist.build_media_filter(f)
    return dict(zip([a.split(":")[0] for a in args], [v[d.split(":")[0][1:]] for d in decl]))


def test_filter_ranges_step_past_each_end():
    got = _filter(year_from=2010, year_to=2015, score_min=70, episodes_min=1, episodes_max=13,
                  duration_min=20, duration_max=30)
    # inclusive UI bounds become AniList's strict greater/lesser
    assert got["startDate_greater"] == 20099999
    assert got["startDate_lesser"] == 20160000
    assert got["averageScore_greater"] == 69
    assert got["episodes_greater"] == 0 and got["episodes_lesser"] == 14
    assert got["duration_greater"] == 19 and got["duration_lesser"] == 31


def test_filter_drops_unknown_enums_and_keeps_false():
    got = _filter(formats=["TV", "NOVEL", "bogus"], statuses=["RELEASING", "nope"],
                  sources=["LIGHT_NOVEL", "x"], country="US", season="SPRING", year="2024",
                  on_list=False, services=["5", "", "abc", 7])
    assert got["format_in"] == ["TV"]  # NOVEL is a manga format; one bad enum fails the query
    assert got["status_in"] == ["RELEASING"]
    assert got["source_in"] == ["LIGHT_NOVEL"]
    assert "countryOfOrigin" not in got
    assert got["season"] == "SPRING" and got["seasonYear"] == 2024
    assert got["onList"] is False  # "hide what's on my list" is a real filter
    assert got["licensedById_in"] == [5, 7]


def test_filter_exclusions_and_tag_rank():
    got = _filter(genres=["Drama"], exclude_genres=["Ecchi"], tags=["Iyashikei"],
                  exclude_tags=["Gore"], min_tag_rank=60)
    assert got["genre_in"] == ["Drama"] and got["genre_not_in"] == ["Ecchi"]
    assert got["tag_in"] == ["Iyashikei"] and got["tag_not_in"] == ["Gore"]
    assert got["minimumTagRank"] == 60
    # a tag-rank floor without tags is meaningless and isn't sent
    assert "minimumTagRank" not in _filter(min_tag_rank=60)


def test_filter_signature_is_order_stable():
    a = anilist.filter_signature({"formats": ["TV", "MOVIE"], "year": None, "on_list": False})
    b = anilist.filter_signature({"on_list": False, "formats": ["MOVIE", "TV"], "tags": []})
    assert a == b and "on_list=false" in a
    assert anilist.filter_signature({"formats": [], "year": None}) == ""


def test_filter_popularity_floor_is_inclusive():
    assert _filter(popularity_min=10000)["popularity_greater"] == 9999
    assert "popularity_greater" not in _filter(popularity_min=0)
    assert "popularity_greater" not in _filter(popularity_min="lots")


# ── the Best match order ─────────────────────────────────────────────────────

def test_tag_match_takes_the_weakest_chosen_tag():
    tags = [{"name": "Iyashikei", "rank": 88}, {"name": "Cute Girls Doing Cute Things", "rank": 61},
            {"name": "Rural", "rank": 99}]
    got = anilist.tag_match(tags, ["iyashikei", "Cute Girls Doing Cute Things"])
    assert got == {"ranks": {"iyashikei": 88, "Cute Girls Doing Cute Things": 61}, "min": 61, "avg": 74}
    # a chosen tag the title doesn't carry counts as nothing
    assert anilist.tag_match(tags, ["Iyashikei", "Mecha"])["min"] == 0
    assert anilist.tag_match(tags, []) is None


def test_match_order_weakest_then_average_then_popularity():
    def item(i, lo, avg, pop):
        return {"id": i, "popularity": pop, "tag_match": {"min": lo, "avg": avg}}
    got = anilist.match_order([item(1, 70, 80, 5), item(2, 90, 90, 1), item(3, 70, 85, 1),
                               item(4, 70, 80, 9)])
    assert [m["id"] for m in got] == [2, 3, 4, 1]


def _catalogue(n_by_rank):
    """Fake AniList: titles with a rank each, popularity falling with the id, served
    the way Page{media(minimumTagRank, sort:POPULARITY_DESC)} would, ten a page."""
    titles = []
    for rank, n in n_by_rank.items():
        titles += [{"id": len(titles) + k, "rank": rank} for k in range(n)]
    calls = []

    def fetch_page(floor, page):
        calls.append((floor, page))
        hits = [t for t in titles if t["rank"] >= floor]  # sorted by id = by popularity
        chunk = hits[(page - 1) * 10:page * 10]
        return chunk, page * 10 < len(hits)
    return titles, fetch_page, calls


def test_gather_answers_a_small_set_in_one_request():
    titles, fetch_page, calls = _catalogue({95: 3, 40: 4})
    got = anilist.gather_matches(fetch_page)
    assert calls == [(0, 1)]
    assert got["floor"] == 0 and len(got["pool"]) == 7


def test_gather_walks_the_bands_down_so_strong_unknowns_are_kept():
    # the strong matches are the least known: a popularity cut would lose them
    titles, fetch_page, calls = _catalogue({30: 25, 92: 4, 80: 4, 65: 1})
    got = anilist.gather_matches(fetch_page, requests=6)
    # your floor's first page, each band whole, then your floor's next pages to the cap
    assert calls == [(0, 1), (90, 1), (75, 1), (60, 1), (0, 2), (0, 3)]
    assert got == {**got, "floor": 60, "cut": False}
    assert {t["id"] for t in titles if t["rank"] >= 60} <= set(got["pool"])
    # given the requests, it reaches the bottom
    titles, fetch_page, calls = _catalogue({30: 25, 92: 4, 80: 4, 65: 1})
    got = anilist.gather_matches(fetch_page, requests=10)
    assert got["floor"] == 0 and len(got["pool"]) == len(titles)


def test_gather_stops_at_the_cap_and_says_how_far_it_got():
    titles, fetch_page, calls = _catalogue({30: 50, 92: 6, 80: 10})
    got = anilist.gather_matches(fetch_page, requests=4)
    # 0/p1, 90/p1 (whole), 75/p1, 75/p2 (whole) — then the cap
    assert calls == [(0, 1), (90, 1), (75, 1), (75, 2)]
    assert got == {**got, "floor": 75, "cut": False}
    assert {t["id"] for t in titles if t["rank"] >= 75} <= set(got["pool"])


def test_gather_a_top_band_too_big_to_fetch_is_not_whole():
    titles, fetch_page, calls = _catalogue({99: 80})
    got = anilist.gather_matches(fetch_page, requests=3)
    assert calls == [(0, 1), (90, 1), (90, 2)]
    assert got["floor"] is None and len(got["pool"]) == 20


def test_gather_starts_from_your_floor_and_stops_when_the_budget_is_low():
    titles, fetch_page, calls = _catalogue({95: 15, 82: 15})
    got = anilist.gather_matches(fetch_page, floor=80)
    assert calls == [(80, 1), (90, 1), (90, 2), (80, 2), (80, 3)]
    assert got["floor"] == 80
    _, fetch_page, calls = _catalogue({95: 15, 82: 15})
    got = anilist.gather_matches(fetch_page, floor=80, room=lambda: False)
    assert calls == [(80, 1)] and got["cut"] and got["floor"] is None


def test_discover_by_match_sorts_pages_and_declares_the_floor(client, monkeypatch):
    def media(i, rank, pop):
        return {"id": i, "title": {"romaji": f"t{i}"}, "popularity": pop,
                "tags": [{"name": "Iyashikei", "rank": rank}]}
    shows = [media(1, 62, 900), media(2, 97, 50), media(3, 81, 400), media(4, 97, 70), media(5, 20, 999)]
    seen = []

    def fake_post(query, variables=None, token=None):
        seen.append((query, dict(variables)))
        floor = variables.get("minTagRank", 0)
        assert ("$minTagRank:Int" in query) == bool(floor)
        assert "tags { name rank }" in query and variables["sort"] == ["POPULARITY_DESC"]
        hits = sorted([m for m in shows if m["tags"][0]["rank"] >= floor], key=lambda m: -m["popularity"])
        return {"Page": {"media": hits[:2] if variables["page"] == 1 else hits[2:4],
                         "pageInfo": {"hasNextPage": variables["page"] == 1 and len(hits) > 2}}}

    monkeypatch.setattr(anilist, "_post", fake_post)
    monkeypatch.setattr(anilist, "_budget", lambda min_left=8: True)
    r = client.get("/api/anime/discover?tags=Iyashikei&sort=match&page=1")
    d = r.get_json()["data"]
    order = [m["id"] for m in d["items"]]
    assert order == [4, 2, 3, 1, 5]  # 97 (better known), 97, 81, 62, 20
    assert d["items"][0]["tag_match"]["min"] == 97
    # six requests reach the 60% band whole; the 20% one came in as a best-known title
    assert d["match"] == {"floor": 60, "everything": False, "total": 5, "cut": False}
    calls = len(seen)
    # the next page comes from the same gathered list, no new requests
    r2 = client.get("/api/anime/discover?tags=Iyashikei&sort=match&page=2&").get_json()["data"]
    assert len(seen) == calls and r2["items"] == []
    # sort=match with nothing to match falls back to the ordinary dial
    monkeypatch.setattr(anilist, "_post", lambda q, v=None, token=None: {"Page": {"media": []}})
    assert client.get("/api/anime/discover?formats=TV&sort=match").get_json()["data"]["sort"] == "popular"
    assert client.get("/api/anime/discover?formats=TV&sort=bogus").get_json()["data"]["sort"] == "popular"


# ── seasons ──────────────────────────────────────────────────────────────────

def test_december_is_next_years_winter():
    dec = datetime.datetime(2026, 12, 5, tzinfo=datetime.timezone.utc)
    assert anilist._current_season(dec) == ("WINTER", 2027)
    sep = datetime.datetime(2026, 9, 28, tzinfo=datetime.timezone.utc)
    assert anilist._current_season(sep) == ("FALL", 2026)
    assert anilist._season_start("WINTER", 2027) == 20261201
    assert anilist._season_start("FALL", 2026) == 20260901


# ── the franchise guide ──────────────────────────────────────────────────────

def _n(i, fmt="TV", start=(2010, 1, 1), eps=12, typ="ANIME"):
    return {"id": i, "type": typ, "format": fmt, "episodes": eps, "start": list(start),
            "title": f"t{i}", "adult": False, "status": "FINISHED"}


def _graph(nodes, edges):
    g = {i: {"self": n, "edges": []} for i, n in nodes.items()}
    for a, rel, b in edges:
        g[a]["edges"].append({"relation": rel, "media": nodes[b]})
    return g


def test_franchise_finds_the_main_line_from_an_ova():
    nodes = {
        1: _n(1, start=(2010, 4, 1), eps=24),
        2: _n(2, start=(2012, 4, 1), eps=12),
        3: _n(3, "OVA", start=(2011, 1, 1), eps=2),
        4: _n(4, "SPECIAL", start=(2013, 1, 1), eps=1),
        5: _n(5, "TV", start=(2015, 1, 1), eps=12),       # a spin-off series
        6: _n(6, "MOVIE", start=(2014, 1, 1), eps=1),     # a recap film
        7: _n(7, "TV", start=(2020, 1, 1), eps=24),       # a remake
        8: _n(8, "MANGA", typ="MANGA"),
        9: _n(9, "TV", start=(2016, 1, 1)),               # crossover cameo
    }
    edges = [
        (3, "PARENT", 1), (1, "SIDE_STORY", 3),
        (1, "SEQUEL", 2), (2, "PREQUEL", 1),
        (2, "SIDE_STORY", 4), (1, "SPIN_OFF", 5), (1, "SUMMARY", 6),
        (1, "ALTERNATIVE", 7), (1, "ADAPTATION", 8), (1, "CHARACTER", 9),
    ]
    g = _graph(nodes, edges)
    del g[8], g[9]  # the walk never expands across ADAPTATION/CHARACTER edges
    items = anilist.build_franchise(3, g)
    by = {it["id"]: it for it in items}
    assert set(by) == {1, 2, 3, 4, 5, 6, 7}  # no manga, no cameo
    assert by[1]["kind"] == by[2]["kind"] == "main"
    assert by[3]["kind"] == "side" and by[3]["is_root"]
    assert by[4]["kind"] == "side"
    assert by[5]["kind"] == "spin-off"
    assert by[6]["kind"] == "recap"
    assert by[7]["kind"] == "alternative"
    assert by[1]["relation"] == "PARENT"  # how the root (the OVA) relates to it
    assert [it["id"] for it in items] == [1, 3, 2, 4, 6, 5, 7]  # release order


def test_franchise_unknown_root_is_empty():
    assert anilist.build_franchise(99, {}) == []


# ── the sequel radar ─────────────────────────────────────────────────────────

def test_sequel_radar_buckets_and_ranks():
    seeds = [{"id": 1, "title": "A"}, {"id": 2, "title": "B"}]
    out_now = dict(_n(10, start=(2022, 1, 1)), status="FINISHED")
    side = dict(_n(11, "OVA", start=(2023, 1, 1)), status="FINISHED")
    soon = dict(_n(12, start=(2027, 1, 1)), status="NOT_YET_RELEASED")
    dead = dict(_n(13), status="CANCELLED")
    planned = dict(_n(14), status="FINISHED")
    rels = {
        1: {"edges": [{"relation": "SEQUEL", "media": out_now},
                      {"relation": "SIDE_STORY", "media": side},
                      {"relation": "SEQUEL", "media": dead},
                      {"relation": "SEQUEL", "media": planned},
                      {"relation": "PREQUEL", "media": dict(_n(15), status="FINISHED")}]},
        2: {"edges": [{"relation": "SEQUEL", "media": soon},
                      {"relation": "SEQUEL", "media": out_now}]},
    }
    r = anilist.find_sequels(seeds, rels, listed={1, 2, 14})
    assert [row["media"]["id"] for row in r["out_now"]] == [10, 11]  # sequels lead
    assert r["out_now"][0]["after"] == [{"id": 1, "title": "A", "cover": None},
                                        {"id": 2, "title": "B", "cover": None}]
    assert r["out_now"][1]["kind"] == "side"
    assert [row["media"]["id"] for row in r["coming"]] == [12]
    assert all(row["media"]["id"] not in (13, 14, 15) for row in r["out_now"] + r["coming"])


# ── list statistics ──────────────────────────────────────────────────────────

def _e(mid, status="COMPLETED", score=0, progress=12, crowd=None, genres=("Drama",),
       completed=None, updated=None, eps=12, dur=24, fmt="TV", repeat=0):
    return {"status": status, "progress": progress, "repeat": repeat, "score": score,
            "updated_at": updated, "started_at": None, "completed_at": completed,
            "media": {"id": mid, "title": f"t{mid}", "format": fmt, "episodes": eps,
                      "duration": dur, "genres": list(genres), "score": crowd, "year": 2020,
                      "source": "MANGA", "country": "JP", "studios": [{"id": 1, "name": "S"}],
                      "tags": ["Iyashikei"], "next_episode": None}}


def test_stats_totals_buckets_and_takes():
    now = 1_800_000_000
    entries = [
        _e(1, score=90, crowd=70, completed="2025-03-02"),
        _e(1, score=90, crowd=70, completed="2025-03-02"),  # same title on a custom list
        _e(2, score=40, crowd=85, completed="2025-07-10", genres=("Comedy",)),
        _e(3, status="CURRENT", progress=3, updated=now - 60 * 86400),
        _e(4, status="PLANNING", progress=0, eps=None),
        _e(5, status="DROPPED", progress=2),
        _e(6, fmt="MOVIE", eps=1, dur=None, progress=1, completed="2024-12-31", repeat=1),
    ]
    s = anilist.compute_stats(entries, now=now)
    t = s["totals"]
    assert t["titles"] == 6 and t["watched"] == 5 and t["planning"] == 1
    # 12+12+3+2 TV episodes at 24m, plus a 90m film watched twice
    assert t["episodes"] == 31 and t["minutes"] == 29 * 24 + 180
    assert t["mean_score"] == 65.0
    assert t["backlog_minutes"] == 12 * 24 and t["backlog_guessed"] == 1
    assert t["completion_rate"] == 75  # 3 finished vs 1 dropped
    assert {b["score"]: b["count"] for b in s["scores"]}[90] == 1
    assert {b["score"]: b["count"] for b in s["scores"]}[40] == 1
    assert s["hot_takes"]["higher"][0]["media"]["id"] == 1
    assert s["hot_takes"]["lower"][0]["diff"] == -45
    assert [x["media"]["id"] for x in s["stalled"]] == [3]
    assert s["wrapped"]["2025"]["completed"] == 2
    assert s["wrapped"]["2025"]["months"][2] == 1 and s["wrapped"]["2025"]["months"][6] == 1
    assert s["wrapped"]["2025"]["best"][0]["id"] == 1
    assert [l["length"] for l in s["lengths"]][0] == "1"  # all buckets, fixed axis
    assert s["genres"][0]["genre"] == "Drama"


# ── taste comparison ─────────────────────────────────────────────────────────

def _m(mid, genres=("Drama",)):
    return {"id": mid, "title": f"t{mid}", "genres": list(genres), "score": 70}


def test_compare_perfect_agreement_and_picks():
    mine = {i: {"status": "COMPLETED", "score": 10 * i, "media": _m(i)} for i in range(1, 6)}
    theirs = {i: {"status": "COMPLETED", "score": 10 * i + 5, "media": _m(i)} for i in range(1, 6)}
    theirs[9] = {"status": "COMPLETED", "score": 95, "media": _m(9)}
    mine[9] = {"status": "PLANNING", "score": 0, "media": _m(9)}
    theirs[8] = {"status": "COMPLETED", "score": 60, "media": _m(8)}  # below the pick bar
    c = anilist.compare_lists(mine, theirs)
    assert c["affinity"] == 100
    assert c["shared"] == 5 and c["mean_diff"] == 5.0
    assert c["genre_similarity"] == 100
    assert [p["media"]["id"] for p in c["their_picks"]] == [9]
    assert c["their_picks"][0]["planned"] is True


def test_compare_needs_three_pairs_for_affinity():
    mine = {1: {"status": "COMPLETED", "score": 80, "media": _m(1)}}
    theirs = {1: {"status": "COMPLETED", "score": 20, "media": _m(1)}}
    c = anilist.compare_lists(mine, theirs)
    assert c["affinity"] is None and c["disagreements"][0]["diff"] == 60


# ── notifications, reviews, advanced scores ──────────────────────────────────

def test_airing_notification_text_is_assembled():
    n = anilist.norm_notification({
        "id": 1, "type": "AIRING", "episode": 12, "contexts": ["Episode ", " of ", " aired."],
        "media": {"id": 5, "type": "ANIME", "title": {"english": "Frieren"}, "coverImage": {}},
    })
    assert n["text"] == "Episode 12 of Frieren aired." and n["group"] == "airing"
    f = anilist.norm_notification({"id": 2, "type": "FOLLOWING", "context": " started following you.",
                                   "user": {"id": 3, "name": "kai", "avatar": {"large": None}}})
    assert f["group"] == "follows" and f["user"]["name"] == "kai" and f["text"] is None


def test_review_rules():
    assert anilist.validate_review("x" * 20, "y" * 2200, 80) == []
    problems = anilist.validate_review("short", "y" * 10, 101)
    assert len(problems) == 3


def test_advanced_scores_follow_category_order():
    cats = ["Story", "Characters", "Visuals"]
    assert anilist.advanced_score_list({"Visuals": 8, "Story": "9"}, cats) == [9.0, 0.0, 8.0]
    assert anilist.advanced_score_list(None, cats) == [0.0, 0.0, 0.0]


def test_entry_carries_its_timestamps_and_category_scores():
    # the title page's list panel shows "last changed" and "on your list since"
    e = anilist._norm_entry({
        "id": 1, "status": "COMPLETED", "score": 80, "progress": 10,
        "advancedScores": {"Story": 85, "Audio": 0}, "updatedAt": 1790000000, "createdAt": 1768700000,
    })
    assert e["updated_at"] == 1790000000 and e["created_at"] == 1768700000
    assert e["advanced_scores"] == {"Story": 85, "Audio": 0}
    # lighter card queries don't ask for them: absent, not an error
    bare = anilist._norm_entry({"id": 2, "status": "PLANNING"})
    assert bare["updated_at"] is None and bare["created_at"] is None


def test_custom_list_memberships():
    assert anilist._custom_lists([{"name": "Comfy", "enabled": True},
                                  {"name": "Rewatch", "enabled": False}]) == ["Comfy"]
    assert anilist._custom_lists({"Comfy": True, "Rewatch": False}) == ["Comfy"]


# ── the batch cache ──────────────────────────────────────────────────────────

def test_cached_many_fetches_only_misses_and_survives_failure(client, monkeypatch):
    monkeypatch.setattr(cache, "_mem", OrderedDict())
    calls = []

    def fetch(missing):
        calls.append(sorted(missing))
        return {k: k.upper() for k in missing}

    assert cache.cached_many(["a", "b"], 60, fetch) == {"a": "A", "b": "B"}
    assert cache.cached_many(["a", "b", "c"], 60, fetch) == {"a": "A", "b": "B", "c": "C"}
    assert calls == [["a", "b"], ["c"]]

    def boom(missing):
        raise RuntimeError("rate limited")

    with pytest.raises(RuntimeError):
        cache.cached_many(["d"], 60, boom)  # nothing stale to fall back on
    # expired-but-present values are served when the refresh fails
    assert cache.cached_many(["a"], 0, boom) == {"a": "A"}


# ── routes ───────────────────────────────────────────────────────────────────

def test_personal_routes_need_the_account(client):
    for path in ("/api/anime/sequels", "/api/anime/stats", "/api/anime/notifications"):
        assert client.get(path).status_code == 401


def test_schedule_window_is_validated(client, monkeypatch):
    seen = {}
    monkeypatch.setattr(anilist, "airing_schedule",
                        lambda s, e, token=None: seen.update(s=s, e=e) or {"items": []})
    assert client.get("/api/anime/schedule?start=100&end=50").status_code == 400
    assert client.get(f"/api/anime/schedule?start=0&end={30 * 86400}").status_code == 400
    r = client.get("/api/anime/schedule?start=1000&end=2000")
    assert r.status_code == 200 and seen == {"s": 1000, "e": 2000}


def test_review_and_bulk_validation(client, monkeypatch):
    from server.api import anime as anime_api
    monkeypatch.setattr(anime_api, "get_valid_token", lambda p: "tok")
    r = client.post("/api/anime/review", json={"media_id": 1, "summary": "hi", "body": "x", "score": 5})
    assert r.status_code == 400 and "summary" in r.get_json()["error"]
    assert client.post("/api/anime/list/bulk", json={}).status_code == 400
    assert client.post("/api/anime/list/bulk", json={"entry_ids": [1]}).status_code == 400


def test_discover_with_only_a_format_filter_queries(client, monkeypatch):
    got = {}

    def fake(**kw):
        got.update(kw)
        return {"items": [], "has_next": False}

    monkeypatch.setattr(anilist, "discover", fake)
    r = client.get("/api/anime/discover?formats=MOVIE&on_list=0")
    assert r.status_code == 200
    assert got["filters"]["formats"] == ["MOVIE"] and got["filters"]["on_list"] is False
    assert client.get("/api/anime/discover").get_json()["data"]["empty"] is True


def test_social_routes_validate_and_pass_through(client, monkeypatch):
    got = {}
    monkeypatch.setattr(anilist, "forum_threads", lambda **kw: got.update(kw) or {"items": [], "has_next": False})
    monkeypatch.setattr(anilist, "activity_feed", lambda **kw: got.update(kw) or {"items": [], "has_next": True})
    assert client.get("/api/anime/threads?sort=bogus").status_code == 400
    r = client.get("/api/anime/threads?sort=replies&page=2")
    assert r.status_code == 200 and got["sort"] == "replies" and got["page"] == 2
    assert r.get_json()["data"] == {"items": [], "has_next": False}
    assert client.get("/api/anime/activity?kind=nope").status_code == 400
    r = client.get("/api/anime/activity?kind=talk")
    assert r.status_code == 200 and got["kind"] == "talk" and r.get_json()["data"]["has_next"] is True
    # deleting needs the account
    assert client.delete("/api/anime/thread/1/comment/2").status_code == 401
    assert client.delete("/api/anime/activity/1/reply/2").status_code == 401


def test_people_are_drawn_with_their_colour_and_supporter_tier():
    u = anilist._norm_user({"id": 7, "name": "Kai", "avatar": {"large": "a.png"},
                            "options": {"profileColor": "pink"}, "donatorTier": 2})
    assert u == {"id": 7, "name": "Kai", "avatar": "a.png", "color": "pink", "donator": 2}
    # a bare user (older payloads, deleted accounts) still normalises
    assert anilist._norm_user(None) == {"id": None, "name": None, "avatar": None, "color": None, "donator": 0}


def test_one_activity_route(client, monkeypatch):
    monkeypatch.setattr(anilist, "activity", lambda aid: {"id": aid, "kind": "TextActivity"} if aid == 5 else None)
    assert client.get("/api/anime/activity/5").get_json()["data"] == {"id": 5, "kind": "TextActivity"}
    assert client.get("/api/anime/activity/6").status_code == 404


def test_markdown_render_is_memoised(monkeypatch):
    calls = []
    monkeypatch.setattr(anilist, "_MD_MEMO", {})
    monkeypatch.setattr(anilist, "_post", lambda q, v, **kw: calls.append(v) or {"Markdown": {"html": "<p>x</p>"}})
    assert anilist.render_markdown("**x**") == "<p>x</p>"
    assert anilist.render_markdown("**x**") == "<p>x</p>"
    assert len(calls) == 1  # the same draft never costs a second request
    anilist.render_markdown("other")
    assert len(calls) == 2


def test_activity_filter_keeps_the_stream_anime_only():
    assert anilist._activity_filter(None) == "type_in:[TEXT,ANIME_LIST]"
    assert anilist._activity_filter(None, own=True) == "type_in:[TEXT,ANIME_LIST,MESSAGE]"
    assert anilist._activity_filter("talk") == "hasRepliesOrTypeText:true,type_in:[TEXT,ANIME_LIST]"
    assert anilist._activity_filter("list") == "type_in:[ANIME_LIST]"
    assert anilist._activity_filter("text", own=True) == "type:TEXT"


# ── the curtain call ─────────────────────────────────────────────────────────

def _rel(i, relation="SEQUEL", fmt="TV", start=(2020, 1, 1), **kw):
    node = {"id": i, "type": "ANIME", "format": fmt, "status": "FINISHED", "adult": False,
            "title": f"t{i}", "start": list(start)}
    node.update(kw)
    return {"relation": relation, "media": node}


def test_pick_sequel_prefers_the_main_line_then_the_earliest():
    edges = [
        _rel(1, relation="PREQUEL"),
        _rel(2, fmt="OVA", start=(2019, 1, 1)),
        _rel(3, fmt="MOVIE", start=(2022, 1, 1)),
        _rel(4, fmt="TV", start=(2021, 6, 1)),
    ]
    assert anilist.pick_sequel(edges)["id"] == 4
    assert anilist.pick_sequel(edges, seen={4})["id"] == 3


def test_pick_sequel_skips_what_isnt_a_continuation():
    edges = [
        _rel(1, type="MANGA"),
        _rel(2, adult=True),
        _rel(3, fmt="MUSIC"),
        _rel(4, status="CANCELLED"),
        _rel(5, relation="SIDE_STORY"),
    ]
    assert anilist.pick_sequel(edges) is None
    assert anilist.pick_sequel(None) is None


def test_sequel_chain_walks_and_stops(monkeypatch):
    graph = {
        10: {"edges": [_rel(11)]},
        11: {"edges": [_rel(10, relation="PREQUEL"), _rel(12, fmt="MOVIE")]},
        12: {"edges": [_rel(11, relation="PREQUEL")]},
    }
    monkeypatch.setattr(anilist, "relations_batch", lambda ids: {i: graph.get(i) for i in ids})
    monkeypatch.setattr(anilist, "_budget", lambda *a, **k: True)
    assert [n["id"] for n in anilist.sequel_chain(10)] == [11, 12]
    assert [n["id"] for n in anilist.sequel_chain(10, limit=1)] == [11]


def test_match_episode_thread_names_the_episode():
    rows = [
        {"id": 1, "title": "[Spoilers] Show - Episode 120 Discussion", "replyCount": 50},
        {"id": 2, "title": "Episode 12 thoughts?", "replyCount": 90},
        {"id": 3, "title": "[Spoilers] Show - Episode 12 Discussion", "replyCount": 40},
        {"id": 4, "title": "Show - Episode 11 Discussion", "replyCount": 10},
    ]
    assert anilist.match_episode_thread(rows, 12)["id"] == 3  # "Discussion" wins over more replies
    assert anilist.match_episode_thread(rows, 7) is None
    assert anilist.match_episode_thread(rows, None) is None
    assert anilist.match_episode_thread([{"id": 9, "title": "Ep. 05 discussion"}], 5)["id"] == 9


# ── someone's profile, part by part ──────────────────────────────────────────

def test_user_list_keeps_custom_lists_and_leaves_adult_titles_out(client, monkeypatch):
    def media(i, adult=False):
        return {"id": i, "title": {"romaji": f"t{i}"}, "isAdult": adult, "format": "TV"}

    def fake_post(query, variables=None, token=None):
        assert "userName:$n" in query and variables == {"n": "Kai"}
        return {"MediaListCollection": {
            "user": {"id": 7, "name": "Kai", "mediaListOptions": {"scoreFormat": "POINT_10_DECIMAL"}},
            "lists": [
                {"name": "Completed", "status": "COMPLETED", "isCustomList": False, "entries": [
                    {"status": "COMPLETED", "score": 8.5, "score100": 85, "progress": 12, "notes": "  ",
                     "completedAt": {"year": 2026, "month": 3, "day": 4}, "media": media(1)},
                    {"status": "COMPLETED", "score": 9, "score100": 90, "progress": 2, "media": media(2, adult=True)},
                ]},
                {"name": "Comfort", "status": None, "isCustomList": True, "entries": [
                    {"status": "COMPLETED", "score": 8.5, "progress": 12, "notes": "rewatch in winter",
                     "media": media(1)},
                ]},
            ]}}

    monkeypatch.setattr(anilist, "_post", fake_post)
    d = client.get("/api/anime/user/Kai/list").get_json()["data"]
    assert d["user"] == {"id": 7, "name": "Kai", "score_format": "POINT_10_DECIMAL"}
    done, comfort = d["lists"]
    assert [e["media"]["id"] for e in done["entries"]] == [1]
    e = done["entries"][0]
    assert (e["score"], e["score_100"], e["completed_at"], e["notes"]) == (8.5, 85, "2026-03-04", None)
    assert comfort["custom"] and comfort["entries"][0]["notes"] == "rewatch in winter"


def test_user_list_of_nobody_is_a_404(client, monkeypatch):
    monkeypatch.setattr(anilist, "_post", lambda q, v=None, token=None: {"MediaListCollection": None})
    assert client.get("/api/anime/user/nobody/list").status_code == 404


def test_user_stats_sorts_buckets_and_drops_adult_tags(client, monkeypatch):
    def fake_post(query, variables=None, token=None):
        return {"User": {"id": 7, "mediaListOptions": {"scoreFormat": "POINT_10"}, "statistics": {"anime": {
            "count": 3, "meanScore": 7.5,
            "scores": [{"score": 9, "count": 1, "meanScore": 9}, {"score": 6, "count": 2, "meanScore": 6}],
            "releaseYears": [{"releaseYear": 2024, "count": 2}, {"releaseYear": 2001, "count": 1}],
            "tags": [{"tag": {"name": "Iyashikei", "category": "Theme-Slice of Life", "isAdult": False}, "count": 2},
                     {"tag": {"name": "Nudity", "isAdult": True}, "count": 1}],
            "studios": [{"studio": {"id": 3, "name": "Shaft"}, "count": 2, "meanScore": 8}],
            "voiceActors": [{"voiceActor": {"id": 9, "name": {"userPreferred": "Kana Hanazawa"},
                                            "image": {"large": "v.png"}}, "count": 2, "meanScore": 7}],
            "staff": [{"staff": None, "count": 1}],
        }}}}

    monkeypatch.setattr(anilist, "_post", fake_post)
    d = client.get("/api/anime/user/Kai/stats").get_json()["data"]
    assert [r["key"] for r in d["scores"]] == [6, 9]
    assert [r["key"] for r in d["release_years"]] == [2001, 2024]
    assert [t["key"] for t in d["tags"]] == ["Iyashikei"]
    assert d["studios"] == [{"id": 3, "count": 2, "mean": 8, "name": "Shaft"}]
    assert d["voice_actors"][0]["name"] == "Kana Hanazawa" and d["staff"] == []
    assert d["score_format"] == "POINT_10" and d["lengths"] == []


def test_user_writing_has_reviews_threads_and_comments_with_totals(client, monkeypatch):
    def fake_post(query, variables=None, token=None):
        assert variables == {"id": 7} and "userId:$id" in query
        return {
            "r": {"pageInfo": {"total": 1}, "reviews": [{
                "id": 4, "summary": "Quiet and kind", "score": 80, "rating": 3, "ratingAmount": 4,
                "createdAt": 100, "siteUrl": "https://anilist.co/review/4",
                "user": {"id": 7, "name": "Kai"}, "media": {"id": 1, "title": {"romaji": "Mushishi"}}}]},
            "t": {"pageInfo": {"total": 0}, "threads": []},
            "c": {"pageInfo": {"total": 21}, "threadComments": [{
                "id": 5, "comment": "A ~!secret!~ lovely ending", "createdAt": 200, "likeCount": 2,
                "thread": {"id": 6, "title": "[Spoilers] Mushishi - Episode 26 Discussion\n"}}]},
        }

    monkeypatch.setattr(anilist, "_post", fake_post)
    d = client.get("/api/anime/writing/7").get_json()["data"]
    r = d["reviews"]["items"][0]
    assert (d["reviews"]["total"], r["summary"], r["site_url"], r["media"]["title"]) == (
        1, "Quiet and kind", "https://anilist.co/review/4", "Mushishi")
    assert d["threads"] == {"items": [], "total": 0}
    c = d["comments"]["items"][0]
    assert d["comments"]["total"] == 21
    assert c["text"] == "A lovely ending" and c["spoiler"]
    assert c["thread"] == {"id": 6, "title": "[Spoilers] Mushishi - Episode 26 Discussion"}


def test_media_cards_keep_the_order_asked_and_fetch_only_what_isnt_cached(client, monkeypatch):
    asked = []

    def fake_post(query, variables=None, token=None):
        asked.append(variables["ids"])
        rows = [{"id": i, "title": {"romaji": f"t{i}"}, "format": "TV", "status": "FINISHED",
                 "season": "SPRING", "seasonYear": 2015, "averageScore": 80, "isAdult": i == 3}
                for i in variables["ids"]]
        return {"Page": {"media": list(reversed(rows))}}

    monkeypatch.setattr(anilist, "_post", fake_post)
    d = client.get("/api/anime/media_cards?ids=2,1,3,2,x").get_json()["data"]
    assert [m["id"] for m in d] == [2, 1]          # asked order, no repeats, adult left out
    assert (d[0]["format"], d[0]["status"], d[0]["season"], d[0]["year"], d[0]["score"]) == ("TV", "FINISHED", "SPRING", 2015, 80)
    assert "mediaListEntry" not in anilist._CARD_MEDIA
    client.get("/api/anime/media_cards?ids=1,4")
    assert asked == [[2, 1, 3], [4]]


def test_update_user_sends_the_new_profile_fields_by_their_graphql_names(monkeypatch):
    sent = []
    monkeypatch.setattr(anilist, "_post", lambda q, v=None, token=None: sent.append((q, v)) or {"UpdateUser": {"id": 1}})
    anilist.update_user("tok", row_order="title", timezone="+01:00", adult_search=False,
                        donator_badge="hi", section_order=["Watching", "Planning"], nonsense=1)
    q, v = sent[0]
    for gql in ("rowOrder:$row_order", "timezone:$timezone", "includeAdultContentInSearch:$adult_search",
                "donatorBadge:$donator_badge", "animeListOptions:$animeListOptions"):
        assert gql in q
    assert v["animeListOptions"] == {"sectionOrder": ["Watching", "Planning"]}
    assert "nonsense" not in v


def test_favourites_are_put_in_order_one_kind_at_a_time(monkeypatch):
    sent = []
    monkeypatch.setattr(anilist, "_post", lambda q, v=None, token=None: sent.append((q, v)) or {})
    anilist.order_favourites("tok", "character", [9, 3, 5])
    q, v = sent[0]
    assert "UpdateFavouriteOrder(characterIds:$ids,characterOrder:$order)" in q
    assert v == {"ids": [9, 3, 5], "order": [1, 2, 3]}
    for bad in (("planet", [1]), ("anime", []), ("anime", [1, 1]), ("anime", [0])):
        with pytest.raises(ValueError):
            anilist.order_favourites("tok", *bad)


# ── reading (the desktop app's Read room) ────────────────────────────────────

_MANGA = {
    "id": 105778, "idMal": 116778, "format": "MANGA", "status": "RELEASING",
    "title": {"romaji": "Chainsaw Man", "english": None, "native": "チェンソーマン"},
    "synonyms": ["CSM", ""], "coverImage": {"large": "l.jpg", "extraLarge": "xl.jpg", "color": "#e4a15d"},
    "chapters": None, "volumes": None, "genres": ["Action"], "countryOfOrigin": "JP",
    "isAdult": False, "startDate": {"year": 2018},
    "externalLinks": [{"site": "MANGA Plus", "url": "https://mangaplus.shueisha.co.jp/titles/100037",
                       "type": "STREAMING", "language": "English"}, {"site": "Nothing", "url": None}],
}


def test_reading_media_is_flat_and_keeps_where_to_read():
    m = anilist.norm_read_media(_MANGA)
    assert m["title"] == "Chainsaw Man" and m["title_native"] == "チェンソーマン"
    assert m["cover"] == "xl.jpg" and m["synonyms"] == ["CSM"]
    assert m["links"] == [{"site": "MANGA Plus", "url": "https://mangaplus.shueisha.co.jp/titles/100037",
                           "type": "STREAMING", "language": "English"}]
    assert anilist.norm_read_media(None) is None


def test_reading_routes(client, monkeypatch):
    from server.api import anime as anime_api
    # the list is yours: no account, no list
    assert client.get("/api/anime/reading").status_code == 401
    assert client.get("/api/anime/reading/search").status_code == 400
    assert client.get("/api/anime/reading/search?q=x&format=ANIME").status_code == 400
    seen = {}

    def fake_post(q, v=None, token=None):
        seen["q"], seen["v"] = q, v
        if "Page(" in q:
            return {"Page": {"pageInfo": {"hasNextPage": True},
                             "media": [dict(_MANGA, mediaListEntry={"id": 9, "status": "CURRENT", "progress": 12})]}}
        return {"Media": dict(_MANGA, description="A devil.", tags=[{"name": "Gore", "rank": 90}],
                              staff={"edges": [{"role": "Story & Art", "node": {"name": {"full": "Tatsuki Fujimoto"}}}]},
                              relations={"edges": []}, mediaListEntry=None)}

    monkeypatch.setattr(anilist, "_post", fake_post)
    monkeypatch.setattr(anime_api, "_token", lambda: None)
    r = client.get("/api/anime/reading/search?q=chainsaw&format=manga").get_json()["data"]
    assert r["has_next"] and r["items"][0]["entry"]["progress"] == 12
    assert seen["v"]["fmt"] == "MANGA" and "type:MANGA" in seen["q"]
    d = client.get("/api/anime/reading/105778").get_json()["data"]
    assert d["authors"] == [{"name": "Tatsuki Fujimoto", "role": "Story & Art"}]
    assert d["tags"] == ["Gore"] and d["entry"] is None


def test_volumes_go_with_a_list_write(client, monkeypatch):
    from server.api import anime as anime_api
    monkeypatch.setattr(anime_api, "get_valid_token", lambda p: "tok")
    monkeypatch.setattr(anilist, "viewer", lambda t: {"id": 1, "advanced_scoring": []})
    seen = {}

    def fake_post(q, v=None, token=None):
        seen["q"], seen["v"] = q, v
        return {"SaveMediaListEntry": {"id": 3, "status": "CURRENT", "progress": 40}}

    monkeypatch.setattr(anilist, "_post", fake_post)
    r = client.post("/api/anime/list", json={"media_id": 105778, "progress": 40, "progress_volumes": 4})
    assert r.status_code == 200
    assert seen["v"]["volumes"] == 4 and "progressVolumes:$volumes" in seen["q"]

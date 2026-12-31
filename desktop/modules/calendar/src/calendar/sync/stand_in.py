#!/usr/bin/env python3
"""Stands in for Google Calendar, Microsoft Graph and Notion's MCP server, to try the
calendar without anybody's account: `uv run --with python-dateutil stand_in.py 8941`.

It keeps one list of events and does what those services' documentation says they do,
as far as Tubcal asks. A debug build is pointed at it with TUBCAL_GOOGLE_AT,
TUBCAL_GRAPH_AT and TUBCAL_NOTION_AT (http://127.0.0.1:8941).
"""
import base64, copy, datetime as dt, hashlib, http.server, json, re, sys, urllib.parse as up, uuid
from zoneinfo import ZoneInfo
from dateutil.rrule import rrulestr

ME = "me@tubcal.test"
UTC = dt.timezone.utc
STATE = {}


def empty():
    STATE.clear()
    STATE.update(n=1, floor=0, g={}, m={}, n_={}, codes={}, refresh={}, mails=[])


empty()


def bump():
    STATE["n"] += 1
    return STATE["n"]


def now():
    return dt.datetime.now(UTC).strftime("%Y-%m-%dT%H:%M:%SZ")


class No(Exception):
    def __init__(self, status, reason="", message=""):
        self.status, self.reason, self.message = status, reason, message


# ── Google ───────────────────────────────────────────────────────────────────

def g_time(v):
    if v.get("date"):
        return dt.datetime.fromisoformat(v["date"]).replace(tzinfo=UTC)
    t = dt.datetime.fromisoformat(v["dateTime"].replace("Z", "+00:00"))
    return t if t.tzinfo else t.replace(tzinfo=ZoneInfo(v["timeZone"]))


def g_clean(e):
    for k in ("start", "end"):
        if k in e:
            e[k] = {a: b for a, b in e[k].items() if b is not None}
            if "date" in e[k] and "dateTime" in e[k]:
                raise No(400, "invalid", "Invalid start time.")
            if "dateTime" in e[k]:
                # comes back with the offset in it, as Google does
                e[k]["dateTime"] = g_time(e[k]).isoformat()
    return {k: v for k, v in e.items() if v not in (None, "", [])}


def g_put(e):
    e = g_clean(e)
    e["etag"] = f'"{bump()}"'
    e["_n"] = STATE["n"]
    e["updated"] = now()
    STATE["g"][e["id"]] = e
    return e


def g_times(m):
    """The starts of a repeating event, without what was taken out by its rule."""
    s = g_time(m["start"])
    if "recurrence" not in m:
        return [s]
    zone = ZoneInfo(m["start"]["timeZone"]) if m["start"].get("timeZone") else UTC
    local = s.astimezone(zone).replace(tzinfo=None)
    out = []
    for line in m["recurrence"]:
        if line.startswith("RRULE:"):
            text = re.sub(r"UNTIL=(\d{8}T\d{6})Z", lambda x: "UNTIL=" + dt.datetime.strptime(x[1], "%Y%m%dT%H%M%S").replace(tzinfo=UTC).astimezone(zone).strftime("%Y%m%dT%H%M%S"), line)
            out += list(rrulestr(text, dtstart=local)[:400])
    gone = set()
    for line in m["recurrence"]:
        if line.startswith("EXDATE"):
            for x in line.split(":", 1)[1].split(","):
                gone.add(x.rstrip("Z"))
    return [t.replace(tzinfo=zone) for t in out if t.strftime("%Y%m%dT%H%M%S") not in gone]


def g_number(m, t):
    return m["id"] + "_" + (t.strftime("%Y%m%d") if "date" in m["start"] else t.astimezone(UTC).strftime("%Y%m%dT%H%M%SZ"))


def g_instance(i):
    """A day of a repeating event that isn't one of its own yet."""
    if i in STATE["g"]:
        return STATE["g"][i]
    main = STATE["g"].get(i.rsplit("_", 1)[0])
    if not main or main["status"] == "cancelled":
        raise No(404, "notFound", "Not Found")
    for t in g_times(main):
        if g_number(main, t) == i:
            long = g_time(main["end"]) - g_time(main["start"])
            day = "date" in main["start"]
            w = (lambda x: {"date": x.strftime("%Y-%m-%d")}) if day else (lambda x: {"dateTime": x.isoformat(), "timeZone": main["start"]["timeZone"]})
            e = {k: v for k, v in copy.deepcopy(main).items() if k not in ("recurrence", "_n")}
            e.update(id=i, recurringEventId=main["id"], originalStartTime=w(t), start=w(t), end=w(t + long))
            return e
    raise No(404, "notFound", "Not Found")


def mail(to):
    """Whoever the real one would have written to."""
    STATE["mails"] += [a for a in to if a != ME]


def google(h, method, path, q, body):
    if path == "/calendars/primary":
        return {"id": ME, "summary": ME, "timeZone": "Europe/Madrid"}
    if path == "/users/me/calendarList":
        return {"items": [
            {"id": "holidays@group.v.calendar.google.com", "summary": "Holidays", "backgroundColor": "#0b8043", "accessRole": "reader", "selected": True},
            {"id": ME, "summary": ME, "summaryOverride": "Personal", "backgroundColor": "#9fe1e7", "accessRole": "owner", "primary": True, "selected": True, "defaultReminders": [{"method": "popup", "minutes": 30}]},
        ]}
    m = re.fullmatch(r"/calendars/([^/]+)/events(?:/([^/]+))?(/instances)?", path)
    if not m:
        raise No(404)
    cal, i, inst = up.unquote(m[1]), up.unquote(m[2] or ""), m[3]
    if cal != ME:
        return {"items": [], "nextSyncToken": "x"}
    G = STATE["g"]
    if not i and method == "GET":
        rows = sorted(G.values(), key=lambda e: e["_n"])
        if "iCalUID" in q:
            rows = [e for e in rows if e["iCalUID"] == q["iCalUID"]]
        elif "syncToken" in q:
            if int(q["syncToken"]) < STATE["floor"]:
                raise No(410, "fullSyncRequired", "Sync token is no longer valid, a full sync is required.")
            rows = [e for e in rows if e["_n"] > int(q["syncToken"])]
        elif q.get("showDeleted") != "true":
            rows = [e for e in rows if e["status"] != "cancelled" or "recurringEventId" in e]
        at = int(q.get("pageToken", 0))
        # what's cancelled has little left of it
        part = [e if e["status"] != "cancelled" else {k: e[k] for k in ("id", "status", "etag", "recurringEventId", "originalStartTime") if k in e} for e in rows[at:at + 2]]
        out = {"items": part}
        if at + 2 < len(rows):
            out["nextPageToken"] = str(at + 2)
        else:
            out["nextSyncToken"] = str(STATE["n"])
        return out
    if i == "import" and method == "POST":
        people = [a["email"] for a in body.get("attendees", [])]
        if body.get("organizer", {}).get("email", ME) != ME and ME not in people:
            raise No(403, "participantIsNeitherOrganizerNorAttendee", "The owner of the calendar must either be the organizer or an attendee of an event that is imported.")
        old = next((e for e in G.values() if e["iCalUID"] == body["iCalUID"] and "recurringEventId" not in e), None)
        return g_put({"id": old["id"] if old else uuid.uuid4().hex, "status": "confirmed", "reminders": {"useDefault": True}, "organizer": {"email": ME, "self": True}, **body})
    if method in ("POST", "PATCH", "DELETE") and q.get("sendUpdates") == "all":
        by = G.get(i, {}).get("organizer", {}).get("email", ME)
        mail([by] if by != ME else [a["email"] for e in ((body or {}), G.get(i, {})) for a in e.get("attendees", [])])
    if not i and method == "POST":
        if body.get("id") in G:
            raise No(409, "duplicate", "The requested identifier already exists.")
        e = {"status": "confirmed", "iCalUID": body["id"] + "@google.com", "reminders": {"useDefault": True}, "organizer": {"email": ME, "self": True}, **body}
        return g_put(e)
    if inst:
        main = G[i]
        return {"items": [g_instance(g_number(main, t)) for t in g_times(main) if abs((t - dt.datetime.fromisoformat(q["originalStart"].replace("Z", "+00:00"))).total_seconds()) < 1]}
    e = g_instance(i)
    if method == "GET":
        return e
    tag = h.headers.get("If-Match")
    if tag and tag != e["etag"]:
        raise No(412, "conditionNotMet", "Precondition Failed")
    if method == "PATCH":
        if e["status"] == "cancelled" and "recurringEventId" not in e:
            raise No(404, "notFound", "Not Found")
        if "start" in body and "recurrence" in e:
            # the days that differed go by their old start: they're dropped
            for k in [k for k, v in G.items() if v.get("recurringEventId") == i]:
                if g_time(body["start"]) != g_time(e["start"]):
                    G[k] = {**G[k], "status": "cancelled", "_n": bump()}
        e = copy.deepcopy(e)
        for k, v in body.items():
            e[k] = {**e.get(k, {}), **v} if k in ("start", "end") else v
        return g_put(e)
    if method == "DELETE":
        if e["status"] == "cancelled":
            raise No(410, "deleted", "Resource has been deleted")
        g_put({**copy.deepcopy(e), "status": "cancelled"})
        for v in list(G.values()):
            if v.get("recurringEventId") == i:
                g_put({**v, "status": "cancelled"})
        return None


# ── Microsoft ────────────────────────────────────────────────────────────────

DAYS = ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"]


def m_utc(v):
    t = dt.datetime.fromisoformat(v["dateTime"].split(".")[0])
    zone = {"GMT Standard Time": "Europe/London"}.get(v["timeZone"], v["timeZone"])
    return t.replace(tzinfo=ZoneInfo(zone))


def m_out(t):
    return {"dateTime": t.astimezone(UTC).strftime("%Y-%m-%dT%H:%M:%S.0000000"), "timeZone": "UTC"}


def m_put(e):
    e["@odata.etag"] = f'W/"{bump()}"'
    e["lastModifiedDateTime"] = now()
    STATE["m"][e["id"]] = e
    return e


def m_times(e):
    s = m_utc(e["start"]).astimezone(ZoneInfo(e["originalStartTimeZone"]))
    p, r = e["recurrence"]["pattern"], e["recurrence"]["range"]
    if p["type"] != "weekly":
        raise No(501, "", "The stand-in only knows weekly")
    out, day = [], s
    week = s - dt.timedelta(days=s.weekday())
    for w in range(0, 60, p["interval"]):
        for d in range(7):
            day = (week + dt.timedelta(days=7 * w + d)).replace(hour=s.hour, minute=s.minute)
            if day >= s and DAYS[d] in p["daysOfWeek"]:
                out.append(day)
    if r["type"] == "endDate":
        out = [t for t in out if t.strftime("%Y-%m-%d") <= r["endDate"]]
    if r["type"] == "numbered":
        out = out[:r["numberOfOccurrences"]]
    return [t for t in out if "OID.%s.%s" % (e["id"], t.strftime("%Y-%m-%d")) not in e["cancelledOccurrences"]]


def m_body(e, b):
    b = copy.deepcopy(b)
    for k in ("start", "end"):
        if k in b:
            if k == "start":
                e["originalStartTimeZone"] = b[k]["timeZone"]
            b[k] = m_out(m_utc(b[k]))
    if b.get("recurrence"):
        e.update(type="seriesMaster")
    if "attendees" in b:
        for a in b["attendees"]:
            a["status"] = {"response": "none"}
    e.update(b)
    return e


def m_new(b, kind):
    i = uuid.uuid4().hex
    e = {"id": i, "iCalUId": "040000" + i, "type": kind, "isAllDay": False, "subject": "", "recurrence": None, "cancelledOccurrences": [], "exceptionOccurrences": [], "isCancelled": False,
         "body": {"contentType": "text", "content": ""}, "location": {"displayName": ""}, "attendees": [], "showAs": "busy", "sensitivity": "normal",
         "organizer": {"emailAddress": {"name": "Me", "address": ME}}, "isReminderOn": True, "reminderMinutesBeforeStart": 15}
    return m_body(e, b)


def m_find(i):
    if i in STATE["m"]:
        return STATE["m"][i], None
    for e in STATE["m"].values():
        for x in e["exceptionOccurrences"]:
            if x["id"] == i:
                return x, e
        if "." in i and i.split(".")[0] == e["id"]:
            t = next((t for t in m_times(e) if t.strftime("%Y-%m-%d") == i.split(".", 1)[1]), None)
            if t:
                x = copy.deepcopy(e)
                long = m_utc(e["end"]) - m_utc(e["start"])
                x.update(id=i, type="occurrence", recurrence=None, start=m_out(t), end=m_out(t + long), originalStart=t.astimezone(UTC).strftime("%Y-%m-%dT%H:%M:%SZ"), cancelledOccurrences=[], exceptionOccurrences=[])
                return x, e
    raise No(404, "ErrorItemNotFound", "The specified object was not found in the store.")


def graph(h, method, path, q, body):
    M = STATE["m"]
    if path == "/me":
        return {"mail": ME, "userPrincipalName": ME}
    if path == "/me/calendars":
        return {"value": [{"id": "C1", "name": "Calendar", "isDefaultCalendar": True, "canEdit": True, "color": "auto", "hexColor": ""}, {"id": "C2", "name": "Birthdays", "canEdit": False, "color": "lightGreen", "hexColor": ""}]}
    if path == "/me/events" and method == "GET":
        uid = re.fullmatch(r"iCalUId eq '(.*)'", q["$filter"])[1]
        return {"value": [{"id": e["id"]} for e in M.values() if e["iCalUId"] == uid]}
    if method in ("POST", "PATCH"):
        mail([a["emailAddress"]["address"] for a in (body or {}).get("attendees", [])])
    if m := re.fullmatch(r"/me/calendars/([^/]+)/events", path):
        if method == "POST":
            for e in M.values():
                if e.get("transactionId") == body.get("transactionId"):
                    return e
            return m_put(m_new(body, "singleInstance"))
        rows = list(M.values()) if m[1] == "C1" else []
        if f := q.get("$filter"):
            since = f.split(" ge ")[1]
            rows = [e for e in rows if e["lastModifiedDateTime"] >= since]
        at = int(q.get("$skip", 0))
        pick = q["$select"].split(",")
        out = {"value": [{k: v for k, v in e.items() if k in pick or k.startswith("@")} for e in rows[at:at + 2]]}
        for v in out["value"]:
            v.pop("cancelledOccurrences", None)
            v.pop("exceptionOccurrences", None)
        if at + 2 < len(rows):
            out["@odata.nextLink"] = f"http://{h.headers['Host']}/v1.0{path}?" + up.urlencode({**q, "$skip": at + 2})
        return out
    m = re.fullmatch(r"/me/events/([^/]+)(?:/(instances|accept|decline|tentativelyAccept))?", path)
    if not m:
        raise No(404)
    e, main = m_find(m[1])
    if m[2] == "instances":
        a, b = (dt.datetime.fromisoformat(q[k]).replace(tzinfo=UTC) for k in ("startDateTime", "endDateTime"))
        out = [x for x in e["exceptionOccurrences"] if a <= m_utc(x["start"]) <= b]
        had = {x["originalStart"] for x in e["exceptionOccurrences"]}
        for t in m_times(e):
            x = m_find(e["id"] + "." + t.strftime("%Y-%m-%d"))[0]
            if a <= t <= b and x["originalStart"] not in had:
                out.append(x)
        return {"value": [{k: x[k] for k in ("id", "start", "originalStart")} for x in out]}
    if m[2]:
        for a in e["attendees"]:
            if a["emailAddress"]["address"] == ME:
                a["status"]["response"] = {"accept": "accepted", "decline": "declined", "tentativelyAccept": "tentativelyAccepted"}[m[2]]
        m_put(main or e)
        return {}
    if method == "GET":
        return e if "$expand" in q else {k: v for k, v in e.items() if k != "exceptionOccurrences"}
    tag = h.headers.get("If-Match")
    if tag and tag != e.get("@odata.etag"):
        raise No(412, "ErrorIrresolvableConflict", "The send or update operation could not be performed because the change key passed in the request does not match the current change key for the item.")
    if method == "PATCH":
        if main is None and ("start" in body or "recurrence" in body) and e["type"] == "seriesMaster" and "start" in body and m_utc(body["start"]) != m_utc(e["start"]):
            e.update(exceptionOccurrences=[], cancelledOccurrences=[])
        m_body(e, body)
        if main:
            if e["type"] == "occurrence":
                e.update(type="exception", id=uuid.uuid4().hex, seriesMasterId=main["id"])
                main["exceptionOccurrences"].append(e)
            m_put(main)
            return e
        return m_put(e)
    if method == "DELETE":
        if main:
            t = dt.datetime.fromisoformat(e["originalStart"].replace("Z", "+00:00")).astimezone(ZoneInfo(main["originalStartTimeZone"]))
            main["cancelledOccurrences"].append("OID.%s.%s" % (main["id"], t.strftime("%Y-%m-%d")))
            main["exceptionOccurrences"] = [x for x in main["exceptionOccurrences"] if x["id"] != e["id"]]
            m_put(main)
        else:
            del M[e["id"]]
        return None


# ── Notion ───────────────────────────────────────────────────────────────────

def notion(h, body):
    name, p = body["method"], body.get("params", {})
    if name == "initialize":
        return {"protocolVersion": p["protocolVersion"], "capabilities": {"tools": {}}, "serverInfo": {"name": "stand-in", "version": "1"}}
    if h.headers.get("Mcp-Session-Id") != "s1":
        raise No(400, "", "No session")
    if name != "tools/call":
        return None
    tool, a = p["name"], p["arguments"]
    N = STATE["n_"]
    cal = {"accountId": "acc", "calendarId": "work"}
    if tool == "notion-calendar-list-calendars":
        return tool_says({"accounts": [{"accountId": "acc", "email": ME, "calendars": [{"calendarId": "work", "name": "Work", "isPrimary": True, "isSelected": True, "isHidden": False}]}]})
    if tool == "notion-calendar-list-events":
        lo, hi = a["timeMin"], a["timeMax"]
        evs = []
        for e in N.values():
            s = e["period"]["start"]
            when = s.get("date") or g_time(s).astimezone(UTC).strftime("%Y-%m-%dT%H:%M:%SZ")
            if lo <= when <= hi:
                evs.append(e)
        return tool_says({"accounts": [{"email": ME, "accountId": "acc", "calendars": [{"calendarId": "work", "events": evs}]}]})
    if tool == "notion-calendar-create-events":
        made = []
        for e in a["events"]:
            i = uuid.uuid4().hex
            mail([x["email"] for x in e.get("attendees", [])])
            N[i] = {"eventId": i, "calendar": e.get("calendar", cal), "summary": e["summary"], "period": e["period"], "isTransparent": False, "eventStatus": "confirmed", "description": e.get("description", ""), "location": e.get("location", "")}
            made.append(N[i])
        return tool_says({"events": made})
    if tool == "notion-calendar-update-events":
        for u in a["updates"]:
            e = N.get(u["event"]["eventId"])
            if not e:
                return {**tool_says({"message": "Event not found"}), "isError": True}
            mail([x["email"] for x in u.get("update", {}).get("attendees", [])])
            e.update(u.get("update", {}))
        return tool_says({"events": []})
    if tool == "notion-calendar-cancel-events":
        for e in a["events"]:
            N.pop(e["eventId"], None)
        return tool_says({"events": []})
    raise No(400, "", "Unknown tool " + tool)


def tool_says(v):
    return {"content": [{"type": "text", "text": json.dumps(v)}], "structuredContent": v, "isError": False}


# ── signing in, and the server ───────────────────────────────────────────────

def token(f):
    if f["grant_type"] == "authorization_code":
        want = STATE["codes"].pop(f["code"], None)
        given = base64.urlsafe_b64encode(hashlib.sha256(f["code_verifier"].encode()).digest()).decode().rstrip("=")
        if not want or want != (given, f["redirect_uri"], f["client_id"]):
            raise No(400, "invalid_grant", "Bad code")
    elif f["refresh_token"] not in STATE["refresh"]:
        raise No(400, "invalid_grant", "Token has been expired or revoked.")
    else:
        del STATE["refresh"][f["refresh_token"]]
    r = uuid.uuid4().hex
    STATE["refresh"][r] = 1
    return {"access_token": "t", "refresh_token": r, "expires_in": 3600, "token_type": "Bearer"}


class H(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *a):
        if "-v" in sys.argv:
            sys.stderr.write("%s\n" % (a[0] % a[1:]))

    def go(self):
        u = up.urlsplit(self.path)
        q = dict(up.parse_qsl(u.query, keep_blank_values=True))
        raw = self.rfile.read(int(self.headers.get("Content-Length") or 0))
        path, method = u.path, self.command
        head = {}
        try:
            if path in ("/_empty", "/_forget", "/_invite", "/_mails"):
                if path == "/_mails":
                    pass
                elif path == "/_empty":
                    empty()
                elif path == "/_forget":
                    STATE["floor"] = bump()
                else:
                    ann, day = {"name": "Ann", "address": "ann@tubcal.test"}, "2027-01-20T10:00:00"
                    g_put({"id": "asked", "iCalUID": "asked@google.com", "status": "confirmed", "summary": "Asked", "start": {"dateTime": day, "timeZone": "UTC"}, "end": {"dateTime": day.replace("10:", "11:"), "timeZone": "UTC"},
                           "organizer": {"email": "ann@tubcal.test", "displayName": "Ann"}, "attendees": [{"email": ME, "self": True, "responseStatus": "needsAction"}, {"email": "ann@tubcal.test", "displayName": "Ann", "responseStatus": "accepted", "organizer": True}]})
                    e = m_new({"subject": "Asked", "start": {"dateTime": day, "timeZone": "UTC"}, "end": {"dateTime": day.replace("10:", "11:"), "timeZone": "UTC"}, "attendees": [{"type": "required", "emailAddress": {"name": "Me", "address": ME}}]}, "singleInstance")
                    e["organizer"] = {"emailAddress": ann}
                    m_put(e)
                out = {"mails": STATE["mails"]}
            elif path in ("/o/oauth2/v2/auth", "/authorize", "/common/oauth2/v2.0/authorize"):
                code = uuid.uuid4().hex
                STATE["codes"][code] = (q["code_challenge"], q["redirect_uri"], q["client_id"])
                self.send_response(302)
                self.send_header("Location", q["redirect_uri"] + "/?" + up.urlencode({"code": code, "state": q["state"]}))
                self.send_header("Content-Length", "0")
                self.end_headers()
                return
            elif path in ("/token", "/common/oauth2/v2.0/token"):
                out = token(dict(up.parse_qsl(raw.decode())))
            elif path == "/register":
                out = {"client_id": "stand-in"}
            else:
                if self.headers.get("Authorization") != "Bearer t":
                    raise No(401, "authError", "Invalid Credentials")
                body = json.loads(raw) if raw else {}
                if path.startswith("/calendar/v3"):
                    out = google(self, method, path[len("/calendar/v3"):], q, body)
                elif path.startswith("/v1.0"):
                    out = graph(self, method, path[len("/v1.0"):], q, body)
                elif path == "/mcp":
                    r = notion(self, body)
                    head["Mcp-Session-Id"] = "s1"
                    if "id" not in body:
                        out = None
                    else:
                        out = {"jsonrpc": "2.0", "id": body["id"], "result": r}
                        if body["method"] == "tools/call":
                            # a long answer comes as a stream, with a sign of life first
                            data = (': hello\n\nevent: message\ndata: %s\n\n' % json.dumps(out)).encode()
                            self.answer(200, data, {**head, "Content-Type": "text/event-stream"})
                            return
                else:
                    raise No(404)
            self.answer(204 if out is None else 200, b"" if out is None else json.dumps(out).encode(), head)
        except No as e:
            v = {"error": e.reason, "error_description": e.message} if "token" in path else {"error": {"code": e.status, "message": e.message, "errors": [{"reason": e.reason}]}}
            self.answer(e.status, json.dumps(v).encode(), head)

    def answer(self, status, data, head):
        self.send_response(status)
        for k, v in {"Content-Type": "application/json", **head}.items():
            self.send_header(k, v)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    do_GET = do_POST = do_PATCH = do_DELETE = go


if __name__ == "__main__":
    port = next((int(a) for a in sys.argv[1:] if a.isdigit()), 8941)
    http.server.ThreadingHTTPServer(("127.0.0.1", port), H).serve_forever()

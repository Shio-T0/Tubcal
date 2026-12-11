"""Only this account gets an answer, on Windows too (server/peers.py): there the TCP
table names the process at the other end of a connection and its token names the
account. The table reading runs everywhere; the rest asks a real Windows."""

import os
import socket
import struct

import pytest

from server import config, peers

windows_only = pytest.mark.skipif(os.name != "nt", reason="asks Windows")


def _v4_row(state, laddr, lport, raddr, rport, pid):
    port = lambda p: p.to_bytes(2, "big") + b"\0\0"  # noqa: E731  (network order, then padding)
    return (struct.pack("<I", state) + socket.inet_aton(laddr) + port(lport)
            + socket.inet_aton(raddr) + port(rport) + struct.pack("<I", pid))


def _v6_row(laddr, lport, raddr, rport, pid):
    port = lambda p: p.to_bytes(2, "big") + b"\0\0"  # noqa: E731
    return (socket.inet_pton(socket.AF_INET6, laddr) + b"\0" * 4 + port(lport)
            + socket.inet_pton(socket.AF_INET6, raddr) + b"\0" * 4 + port(rport)
            + struct.pack("<II", 5, pid))


def _table(rows):
    return struct.pack("<I", len(rows)) + b"".join(rows)


CLIENT, SERVER = ("127.0.0.1", 51234), ("127.0.0.1", 5000)


def test_the_client_end_names_its_process():
    raw = _table([
        _v4_row(2, "0.0.0.0", 445, "0.0.0.0", 0, 4),             # someone else's
        _v4_row(5, *CLIENT, *SERVER, 4242),                     # the client's end
        _v4_row(5, *SERVER, *CLIENT, 99),                       # ours
    ])
    assert peers._pid_in_table(raw, socket.AF_INET, CLIENT, SERVER, my_pid=99) == 4242


def test_a_client_gone_from_the_table_is_none():
    raw = _table([_v4_row(5, *SERVER, *CLIENT, 99)])
    assert peers._pid_in_table(raw, socket.AF_INET, CLIENT, SERVER, my_pid=99) is None


def test_a_table_without_our_own_end_cant_be_trusted():
    # if our own accepted socket isn't where we look, the rows aren't being read right
    raw = _table([_v4_row(5, *CLIENT, *SERVER, 4242)])
    assert peers._pid_in_table(raw, socket.AF_INET, CLIENT, SERVER, my_pid=99) is peers.UNKNOWN
    assert peers._pid_in_table(b"", socket.AF_INET, CLIENT, SERVER, my_pid=99) is peers.UNKNOWN


def test_ipv6_rows():
    c, s = ("::1", 50000), ("::1", 5000)
    raw = _table([_v6_row(*c, *s, 7), _v6_row(*s, *c, 99)])
    assert peers._pid_in_table(raw, socket.AF_INET6, c, s, my_pid=99) == 7


def test_a_short_table_stops_at_its_end():
    raw = _table([_v4_row(5, *CLIENT, *SERVER, 4242), _v4_row(5, *SERVER, *CLIENT, 99)])
    raw = struct.pack("<I", 9) + raw[4:]  # claims more rows than it holds
    assert peers._pid_in_table(raw, socket.AF_INET, CLIENT, SERVER, my_pid=99) == 4242


@pytest.fixture
def connection():
    srv = socket.socket()
    srv.bind(("127.0.0.1", 0))
    srv.listen()
    client = socket.create_connection(srv.getsockname())
    conn, _ = srv.accept()
    yield conn
    for s in (conn, client, srv):
        s.close()


@pytest.mark.parametrize("who, answered", [
    ("S-1-5-21-1-2-3-1001", True),     # this account
    ("S-1-5-18", True),                # LocalSystem, Windows' root
    ("S-1-5-21-1-2-3-1002", False),    # another account
    (peers.DENIED, False),             # a process this account may not look at
    (None, False),                     # gone already
    (peers.UNKNOWN, True),             # Windows couldn't say: not checked
])
def test_who_is_answered(connection, monkeypatch, who, answered):
    monkeypatch.setattr(config, "PEER_CHECK", True)
    monkeypatch.setattr(peers, "owner", lambda sock: who)
    monkeypatch.setattr(peers, "_me", lambda: "S-1-5-21-1-2-3-1001")
    assert peers.allowed(connection) is answered


@windows_only
def test_windows_names_this_account(connection):
    me = peers._me()
    assert isinstance(me, str) and me.startswith("S-1-5-")
    assert peers.owner(connection) == me


@windows_only
def test_windows_serves_this_account(monkeypatch):
    import http.client
    import threading

    from werkzeug.serving import make_server

    monkeypatch.setattr(config, "PEER_CHECK", True)

    def app(environ, start):
        start("200 OK", [("Content-Type", "text/plain")])
        return [b"ok"]

    srv = make_server("127.0.0.1", 0, app, threaded=True, request_handler=peers.OwnUserOnly)
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    try:
        c = http.client.HTTPConnection("127.0.0.1", srv.server_port, timeout=5)
        c.request("GET", "/")
        r = c.getresponse()
        assert (r.status, r.read()) == (200, b"ok")
    finally:
        srv.shutdown()

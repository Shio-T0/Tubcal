"""Only this account's programs may talk to Tubcal.

Binding to 127.0.0.1 keeps other machines out and server/localguard.py keeps other
websites out, but every account on this computer can still open 127.0.0.1:5000,
and the Composing Room's terminal is a shell. So each connection is checked once,
when it's accepted: the kernel says which user owns the other end, and a connection
from anyone but this user (or root, who can read the database anyway) is answered
with a 403 before a byte of its request is read.

The question goes to the kernel over netlink (sock_diag, what `ss` uses): one exact
lookup of the client's socket, about 50 µs, and a kept-alive connection isn't asked
again. Where netlink can't answer, /proc/net/tcp is read instead. On Windows the
TCP table names the process at the other end (GetExtendedTcpTable) and its token
names the account; a process this account may not even look at belongs to another
one. Where none of that can answer, nothing is checked. A client that is gone by
the time it's asked (reset right after sending, so its request would still be read)
is refused. `TUBCAL_PEER_CHECK=0` turns this off, for a proxy that runs as another
user.

The phone doesn't use this: Android keeps apps away from netlink and /proc/net,
so there the API wants the app's access key instead (config.ACCESS_KEY).
"""

import errno
import ipaddress
import logging
import os
import socket
import struct

from werkzeug.serving import WSGIRequestHandler

from . import config

log = logging.getLogger("tubcal")

UNKNOWN = object()  # the kernel couldn't be asked
DENIED = object()   # Windows: a process this account may not look at, so another account's

_NETLINK_SOCK_DIAG = 4
_SOCK_DIAG_BY_FAMILY = 20
_NLMSG_ERROR = 2
_NLM_F_REQUEST = 1
_NO_COOKIE = 0xFFFFFFFF
_warned = False


def _packed(family, ip):
    raw = socket.inet_pton(family, ip)
    return raw + bytes(16 - len(raw))


def _ask_netlink(family, client, server):
    """The uid owning the socket whose local end is `client` and remote end is
    `server`, None if there's no such socket, UNKNOWN if netlink can't say."""
    try:
        nl = socket.socket(socket.AF_NETLINK, socket.SOCK_DGRAM, _NETLINK_SOCK_DIAG)
    except (OSError, AttributeError):
        return UNKNOWN
    try:
        nl.settimeout(1)
        sockid = (struct.pack(">HH", client[1], server[1]) + _packed(family, client[0])
                  + _packed(family, server[0]) + struct.pack("=III", 0, _NO_COOKIE, _NO_COOKIE))
        req = struct.pack("=BBBBI", family, socket.IPPROTO_TCP, 0, 0, 0xFFFFFFFF) + sockid
        nl.send(struct.pack("=IHHII", 16 + len(req), _SOCK_DIAG_BY_FAMILY, _NLM_F_REQUEST, 1, 0) + req)
        reply = nl.recv(8192)
    except OSError:
        return UNKNOWN
    finally:
        nl.close()
    if len(reply) < 20:
        return UNKNOWN
    kind = struct.unpack_from("=H", reply, 4)[0]
    if kind == _NLMSG_ERROR:
        code = -struct.unpack_from("=i", reply, 16)[0]
        return None if code == errno.ENOENT else UNKNOWN
    if kind != _SOCK_DIAG_BY_FAMILY or len(reply) < 16 + 68:
        return UNKNOWN
    return struct.unpack_from("=I", reply, 16 + 64)[0]  # inet_diag_msg.idiag_uid


def _hex_addr(family, ip, port):
    """An address as /proc/net/tcp{,6} writes it: the 32-bit words in host order."""
    raw = socket.inet_pton(family, ip)
    words = struct.unpack(f"={len(raw) // 4}I", raw)
    return "".join(f"{w:08X}" for w in words) + f":{port:04X}"


def _ask_proc(family, client, server):
    name = "/proc/net/tcp6" if family == socket.AF_INET6 else "/proc/net/tcp"
    want = (_hex_addr(family, *client), _hex_addr(family, *server))
    try:
        with open(name) as f:
            next(f, None)
            for line in f:
                cols = line.split()
                if len(cols) > 7 and (cols[1], cols[2]) == want:
                    return int(cols[7])
    except (OSError, ValueError):
        return UNKNOWN
    return None


# ── Windows ───────────────────────────────────────────────────────────────────
#
# GetExtendedTcpTable(TCP_TABLE_OWNER_PID_CONNECTIONS) lists every connection with
# the process that holds it. Rows: MIB_TCPROW_OWNER_PID (state, local address, local
# port, remote address, remote port, pid; 24 bytes) and MIB_TCP6ROW_OWNER_PID (local
# address, scope, port, remote address, scope, port, state, pid; 56 bytes). Ports sit
# in network order in the first two bytes of their DWORD.

_SYSTEM_SID = "S-1-5-18"  # LocalSystem: Windows' root
_AF_INET6_WIN = 23


def _port(raw):
    return int.from_bytes(raw[:2], "big")


def _rows(raw, family):
    """(local address, local port, remote address, remote port, pid) per row."""
    if len(raw) < 4:
        return
    count = struct.unpack_from("<I", raw, 0)[0]
    six = family == socket.AF_INET6
    size = 56 if six else 24
    for i in range(min(count, (len(raw) - 4) // size)):
        off = 4 + i * size
        if six:
            laddr, lport, raddr, rport, pid = struct.unpack_from("<16s4x4s16s4x4s4xI", raw, off)
        else:
            laddr, lport, raddr, rport, pid = struct.unpack_from("<4x4s4s4s4sI", raw, off)
        yield laddr, _port(lport), raddr, _port(rport), pid


def _pid_in_table(raw, family, client, server, my_pid):
    """The pid holding the client's end of the connection, None if it's gone, or
    UNKNOWN when the table doesn't even list our own end (so it can't be read)."""
    c_ip, s_ip = socket.inet_pton(family, client[0]), socket.inet_pton(family, server[0])
    found, ours = None, False
    for laddr, lport, raddr, rport, pid in _rows(raw, family):
        if (laddr, lport, raddr, rport) == (c_ip, client[1], s_ip, server[1]):
            found = pid
        elif (laddr, lport, raddr, rport, pid) == (s_ip, server[1], c_ip, client[1], my_pid):
            ours = True
    return found if ours else UNKNOWN


def _tcp_table(family):
    import ctypes
    from ctypes import wintypes

    get = ctypes.WinDLL("iphlpapi").GetExtendedTcpTable
    get.restype = wintypes.DWORD
    get.argtypes = [ctypes.c_void_p, ctypes.POINTER(wintypes.DWORD), wintypes.BOOL, wintypes.ULONG,
                    ctypes.c_int, wintypes.ULONG]
    af = _AF_INET6_WIN if family == socket.AF_INET6 else socket.AF_INET
    size = wintypes.DWORD(64 * 1024)
    for _ in range(5):
        buf = ctypes.create_string_buffer(size.value)
        rc = get(buf, ctypes.byref(size), False, af, 4, 0)  # 4: TCP_TABLE_OWNER_PID_CONNECTIONS
        if rc == 0:
            return buf.raw
        if rc != 122:  # ERROR_INSUFFICIENT_BUFFER: size now says how much
            return None
        size = wintypes.DWORD(size.value + 16 * 1024)
    return None


def _sid_of(pid):
    """The account (a SID string) running process `pid`: DENIED when this account
    may not look at it, None when there's no such process, UNKNOWN on anything else."""
    import ctypes
    from ctypes import wintypes

    k32 = ctypes.WinDLL("kernel32", use_last_error=True)
    adv = ctypes.WinDLL("advapi32", use_last_error=True)
    k32.OpenProcess.restype = wintypes.HANDLE
    k32.OpenProcess.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
    k32.CloseHandle.argtypes = [wintypes.HANDLE]
    k32.LocalFree.argtypes = [ctypes.c_void_p]
    adv.OpenProcessToken.argtypes = [wintypes.HANDLE, wintypes.DWORD, ctypes.POINTER(wintypes.HANDLE)]
    adv.GetTokenInformation.argtypes = [wintypes.HANDLE, ctypes.c_int, ctypes.c_void_p, wintypes.DWORD,
                                        ctypes.POINTER(wintypes.DWORD)]
    adv.ConvertSidToStringSidW.argtypes = [ctypes.c_void_p, ctypes.POINTER(wintypes.LPWSTR)]

    proc = k32.OpenProcess(0x1000, False, pid)  # PROCESS_QUERY_LIMITED_INFORMATION
    if not proc:
        code = ctypes.get_last_error()
        return DENIED if code == 5 else None if code == 87 else UNKNOWN
    try:
        token = wintypes.HANDLE()
        if not adv.OpenProcessToken(proc, 0x0008, ctypes.byref(token)):  # TOKEN_QUERY
            return DENIED if ctypes.get_last_error() == 5 else UNKNOWN
        try:
            need = wintypes.DWORD(0)
            adv.GetTokenInformation(token, 1, None, 0, ctypes.byref(need))  # 1: TokenUser
            if not need.value:
                return UNKNOWN
            buf = ctypes.create_string_buffer(need.value)
            if not adv.GetTokenInformation(token, 1, buf, need, ctypes.byref(need)):
                return UNKNOWN
            sid = ctypes.c_void_p.from_buffer(buf).value  # TOKEN_USER.User.Sid
            text = wintypes.LPWSTR()
            if not adv.ConvertSidToStringSidW(sid, ctypes.byref(text)):
                return UNKNOWN
            try:
                return text.value
            finally:
                k32.LocalFree(text)
        finally:
            k32.CloseHandle(token)
    finally:
        k32.CloseHandle(proc)


def _ask_windows(family, client, server):
    """The SID running the process at the client's end, None if it's gone, DENIED, or
    UNKNOWN."""
    try:
        raw = _tcp_table(family)
        if raw is None:
            return UNKNOWN
        pid = _pid_in_table(raw, family, client, server, os.getpid())
        if pid is None or pid is UNKNOWN:
            return pid
        return _sid_of(pid)
    except (OSError, AttributeError, ValueError, struct.error):
        return UNKNOWN


_my_sid = None


def _me():
    """Who this server runs as: a uid, or on Windows a SID (UNKNOWN if it can't say)."""
    global _my_sid
    if os.name != "nt":
        return os.getuid()
    if _my_sid is None:
        try:
            _my_sid = _sid_of(os.getpid())
        except (OSError, AttributeError, ValueError):
            _my_sid = UNKNOWN
    return _my_sid if isinstance(_my_sid, str) else UNKNOWN


def owner(sock):
    """Which user owns the other end of an accepted TCP connection on this machine:
    a uid (a SID on Windows), None (no such socket any more), DENIED or UNKNOWN."""
    try:
        server, client = sock.getsockname()[:2], sock.getpeername()[:2]
    except OSError:
        return None  # reset already
    family = sock.family
    if os.name == "nt":
        return _ask_windows(family, client, server)
    uid = _ask_netlink(family, client, server)
    if uid is UNKNOWN:
        uid = _ask_proc(family, client, server)
    return uid


def allowed(sock):
    """Whether this connection may be served (see the module's docstring)."""
    global _warned
    if not config.PEER_CHECK:
        return True
    try:
        ip = ipaddress.ip_address(sock.getpeername()[0])
    except (OSError, ValueError):
        return False
    if not ip.is_loopback and not (ip.version == 6 and ip.ipv4_mapped and ip.ipv4_mapped.is_loopback):
        return True  # another machine; binding to 127.0.0.1 is what keeps those out
    uid = owner(sock)
    me = _me() if uid is not UNKNOWN else UNKNOWN
    if uid is UNKNOWN or me is UNKNOWN:
        if not _warned:
            _warned = True
            log.warning("can't tell which user a connection comes from here; not checking")
        return True
    if uid in (me, 0, _SYSTEM_SID):
        return True
    log.warning("refused a connection from another account (%s)",
                "?" if uid is None or uid is DENIED else uid)
    return False


_REFUSED = (b"HTTP/1.1 403 Forbidden\r\nContent-Type: text/plain; charset=utf-8\r\n"
            b"Connection: close\r\nContent-Length: 51\r\n\r\n"
            b"Tubcal answers only the account that's running it.\n")


class OwnUserOnly(WSGIRequestHandler):
    """Werkzeug's request handler, for connections from this user's programs only."""

    def handle(self):
        if allowed(self.connection):
            return super().handle()
        try:
            self.connection.sendall(_REFUSED)
        except OSError:
            pass

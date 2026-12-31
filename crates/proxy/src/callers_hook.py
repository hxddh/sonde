# sonde: names the place in the program that sent each S3 request.
#
# Put on PYTHONPATH by `sonde run` (unless --no-callers) and the app's Run.
# For boto3 / botocore it adds one header to each S3 request to sonde,
# before it is signed: x-sonde-caller: <file>:<line> <function>, the first
# frame of the program's own code (not the standard library's, not an
# installed package's), then ` < ` and the own frame that called it (the
# caller of a wrapper when in another file; when in its own, then ` < ` and
# the first own frame further out in another file). A request sent from a
# worker thread (boto3's transfer manager) is named by the place that
# handed the work to the pool.
# Two more say the whole way to it, where it is longer than that
# (x-sonde-path: every own frame, innermost first), and which of the
# program's processes sent it (x-sonde-pid).
# sonde reads the headers and never forwards them to the store.
#
# For any other client (one underneath C++ or Rust: Arrow, Polars, Delta,
# Lance), it looks at where the program is every few milliseconds
# (`_sonde_look`) and writes it to the file sonde names in SONDE_PROGRAM:
# the program's own line, the one inside a package's call, the frames that
# led to each, and what the process was doing: computing, loading a module,
# asleep, or waiting for a thread, a child process or another network. sonde
# puts a request to the line the program was at when it was sent. It takes 2% of
# the program's time at most, starts when the program first imports
# something of its own or a package's, and never runs without sonde.
#
# And it says which client sent signed S3 requests to a store that is not
# sonde, at which line, once each: those are not in the run, and the run
# says so (`gone`).
#
# Cheap: nothing is imported at start; the hook is installed when the
# program itself imports botocore. Safe: any failure leaves the program as
# it was, and a sitecustomize of the program's own still runs.
import os
import sys


def _sonde_hook():
    import threading

    here = os.path.dirname(os.path.abspath(__file__)).replace("\\", "/")
    local = threading.local()
    lib = []
    shown = {}

    def libs():
        if lib:
            return lib[0]
        import site
        import sysconfig

        paths = sysconfig.get_paths()
        dirs = {paths[k] for k in ("stdlib", "platstdlib", "purelib", "platlib") if paths.get(k)}
        # installed packages live in more places than sysconfig names (Debian's
        # dist-packages, the user's site)
        try:
            dirs.update(site.getsitepackages())
        except Exception:
            pass
        try:
            dirs.add(site.getusersitepackages())
        except Exception:
            pass
        dirs.update(p for p in sys.path if p and ("site-packages" in p or "dist-packages" in p))
        # each by the name it is told by, and by the one its files are run
        # under, where that is a link to it (Homebrew's Python)
        dirs.update([os.path.realpath(d) for d in dirs if d])
        dirs.add(os.path.dirname(threading.Thread.run.__code__.co_filename))
        lib.append(tuple(sorted({d.replace("\\", "/") for d in dirs if d}, key=len, reverse=True)))
        return lib[0]

    def shown_of(f):
        # (said once for each line: a run asks it of the same few)
        key = (f.f_code, f.f_lineno)
        at = shown.get(key)
        if at is None:
            at = said_of(*key)
            if len(shown) >= 8192:
                shown.clear()
            shown[key] = at
        return at

    def said_of(code, line):
        p = code.co_filename.replace("\\", "/")
        try:
            file = os.path.relpath(p)
        except ValueError:
            file = p
        if file.startswith(".."):
            file = p
        # one separator on every system (Windows' relpath gives backslashes)
        file = file.replace("\\", "/")
        at = "%s:%d %s" % (file, line or 0, code.co_name)
        # a header is printable ASCII: control characters become '?' and non-ASCII escapes
        at = "".join(c if ord(c) >= 0x20 and ord(c) != 0x7F else "?" for c in at)
        return at.encode("ascii", "backslashreplace").decode("ascii")[:200]

    def own(f):
        p = f.f_code.co_filename.replace("\\", "/")
        return not p.startswith("<") and not p.startswith(libs()) and not p.startswith(here)

    def place(f=None):
        f = f or sys._getframe(1)
        while f is not None:
            if own(f):
                at = shown_of(f)
                # and the own frame that called it: in another file, a
                # wrapper's caller, where a request made again is made again;
                # in its own file, that one and then the first own frame
                # further out in another file, only said (the place stays
                # this one: a loop over it is in its file)
                g = f.f_back
                while g is not None and not own(g):
                    g = g.f_back
                if g is None:
                    return at
                if g.f_code.co_filename != f.f_code.co_filename:
                    return at + " < " + shown_of(g)
                h = g.f_back
                while h is not None and (not own(h) or h.f_code.co_filename == f.f_code.co_filename):
                    h = h.f_back
                if h is not None:
                    return at + " < " + shown_of(g) + " < " + shown_of(h)
                return at
            f = f.f_back
        # a worker thread: the place that handed it the work
        return getattr(local, "place", None)

    def path(f=None):
        # every own frame, innermost first, a worker thread's then those
        # that handed it the work; of a deep recursion the innermost and
        # the outermost
        f, frames = f or sys._getframe(1), []
        while f is not None:
            if own(f):
                frames.append(shown_of(f))
            f = f.f_back
        by = getattr(local, "path", None)
        if by:
            frames += by.split(" < ")
        if not frames:
            return None
        if len(frames) > 24:
            frames = frames[:12] + frames[-12:]
        return " < ".join(frames)

    # (as sonde set it: a program that sets its own later names another store)
    set_to = os.environ.get("AWS_ENDPOINT_URL", "")

    # only requests to sonde carry the header: never one to another store
    def to_sonde(url):
        from urllib.parse import urlsplit

        try:
            endpoint = urlsplit(set_to or os.environ.get("AWS_ENDPOINT_URL", ""))
            u = urlsplit(str(url))
            host = u.hostname or ""
            return bool(endpoint.hostname) and u.port == endpoint.port and (host == endpoint.hostname or host.endswith("." + endpoint.hostname))
        except ValueError:
            return False

    def add(request, signature_version=None, **kwargs):
        # a presigned URL is used by someone else, without this header; an
        # unsigned request (botocore.UNSIGNED, not a string) has nothing to sign
        if not isinstance(signature_version, str) or "query" in signature_version or "presign" in signature_version:
            return
        if not to_sonde(getattr(request, "url", "")):
            return
        try:
            at = place()
            if at:
                request.headers["x-sonde-caller"] = at[:606]
                request.headers["x-sonde-pid"] = str(os.getpid())
                way = path()
                if way and way != at:
                    request.headers["x-sonde-path"] = way[:4000]
        except Exception:
            return

    folder = os.environ.get("SONDE_PROGRAM")
    said = set()

    def gone(agent, host, at):
        # a store not sonde that `at` sends to, said once
        if not folder or (agent, host, at) in said or len(said) >= 64:
            return
        said.add((agent, host, at))
        import json
        import time

        line = {"pid": os.getpid(), "time": int(time.time() * 1e6), "elsewhere": [{"agent": agent[:300], "host": host[:300], "at": at or ""}]}
        with open(os.path.join(folder, "%d-elsewhere.places" % os.getpid()), "a") as f:
            f.write(json.dumps({"places": line}) + "\n")

    def sent(headers, host, port, url):
        # a request as its client sends it: one signed for S3 is S3's
        try:
            get = {str(k).lower(): v for k, v in dict(headers or {}).items() if str(k).lower() in ("authorization", "user-agent")}
            text = lambda v: v.decode("latin-1") if isinstance(v, bytes) else str(v or "")
            by = text(get.get("authorization"))
            if "/s3/aws4_request" not in by and "%2Fs3%2Faws4_request" not in str(url):
                return
            where = "%s:%s" % (host, port) if port and port not in (80, 443) else str(host)
            if to_sonde("http://" + where) or (host == "localhost" and to_sonde("http://127.0.0.1:%s" % port)):
                return
            gone(text(get.get("user-agent")), where, place())
        except Exception:
            return

    def patch_urllib3(module):
        from urllib.parse import urlsplit

        try:
            home = (urlsplit(set_to).hostname, urlsplit(set_to).port)
        except ValueError:
            home = None
        pool = module.HTTPConnectionPool
        urlopen = pool.urlopen

        def sonde_urlopen(self, method, url, body=None, headers=None, *args, **kwargs):
            # (nothing more is asked of one to sonde: every request comes by here)
            if (self.host, self.port) != home:
                sent(headers, self.host, self.port, url)
            return urlopen(self, method, url, body, headers, *args, **kwargs)

        pool.urlopen = sonde_urlopen

    def patch_aiohttp(module):
        session = module.ClientSession
        request = session._request

        def sonde_request(self, method, url, **kwargs):
            try:
                from urllib.parse import urlsplit

                to = urlsplit(str(url))
                sent(kwargs.get("headers"), to.hostname, to.port, url)
            except Exception:
                pass
            return request(self, method, url, **kwargs)

        session._request = sonde_request

    def reads_s3(f):
        # DuckDB reads no AWS_ENDPOINT_URL: a file of the program's that
        # hands it `s3://` paths and names no endpoint reads another store
        try:
            import linecache

            lines = linecache.getlines(f.f_code.co_filename)
            text = "".join(l for l in lines if not l.lstrip().startswith("#")).lower()
            if "s3://" in text and "endpoint" not in text:
                gone("duckdb/", "", shown_of(f))
        except Exception:
            return

    def patch_session(module):
        init = module.Session.__init__

        def __init__(self, *args, **kwargs):
            init(self, *args, **kwargs)
            self.register("before-sign.s3", add, unique_id="sonde-caller")

        module.Session.__init__ = __init__
        # work handed to a pool runs under the place that handed it
        from concurrent.futures import ThreadPoolExecutor

        submit = ThreadPoolExecutor.submit

        def sonde_submit(self, fn, *args, **kwargs):
            try:
                at, way = place(), path()
            except Exception:
                at = way = None
            if at is None:
                return submit(self, fn, *args, **kwargs)

            def under(*a, **k):
                before = getattr(local, "place", None), getattr(local, "path", None)
                local.place, local.path = at, way
                try:
                    return fn(*a, **k)
                finally:
                    local.place, local.path = before

            return submit(self, under, *args, **kwargs)

        ThreadPoolExecutor.submit = sonde_submit

    class Loader:
        def __init__(self, inner, patch):
            self.inner, self.patch = inner, patch

        def __getattr__(self, name):
            return getattr(self.inner, name)

        def create_module(self, spec):
            return self.inner.create_module(spec)

        def exec_module(self, module):
            self.inner.exec_module(module)
            try:
                self.patch(module)
            except Exception:
                pass

    class Finder:
        # waits for each of these to be imported, then patches it once
        patches = {"botocore.session": patch_session, "urllib3.connectionpool": patch_urllib3, "aiohttp.client": patch_aiohttp}

        def find_spec(self, name, path=None, target=None):
            patch = self.patches.pop(name, None)
            if patch is None:
                return None
            if not self.patches:
                try:
                    sys.meta_path.remove(self)
                except ValueError:
                    pass
            import importlib.util

            try:
                spec = importlib.util.find_spec(name)
            except Exception:
                return None
            if spec is None or not hasattr(spec.loader, "exec_module"):
                return spec
            spec.loader = Loader(spec.loader, patch)
            return spec

    sys.meta_path.insert(0, Finder())
    if folder and hasattr(sys, "_current_frames") and hasattr(sys, "stdlib_module_names"):
        _sonde_look(folder, own, place, path, reads_s3)


def _sonde_look(folder, own, place, path, reads_s3):
    import _thread
    import threading
    import time

    # as they are now: a program that patches them (gevent) patches its own
    now, clock, lock, get_ident = time.time, time.perf_counter, _thread.allocate_lock, _thread.get_ident
    EVERY, SHARE, WRITE, LONGEST = 0.002, 50, 0.1, 64 << 20
    ASLEEP = ("asyncio/", "selectors.py", "threading.py", "queue.py", "concurrent/")
    CALLS = ("subprocess.py", "http/", "urllib/", "socket.py", "ssl.py")
    CHILD = ("subprocess.py", "multiprocessing/")
    NET = ("http/", "urllib/", "socket.py", "ssl.py")
    # what the process does (docs/dev/run-format.md)
    UNSAID, COMPUTING, LOADING, SLEEPING, THREADS, NETWORK, CHILDREN, CLIENT = range(8)
    # what makes an S3 client: its service's model read, its classes built
    MAKERS = ("boto3/__init__.py", "boto3/session.py", "botocore/session.py", "aiobotocore/session.py")
    MAKES = ("client", "resource", "create_client", "_create_client", "_setup_loader", "_setup_default_session")
    main = get_ident()
    kinds, sleeps, read = {}, {}, set()
    # where the standard library is, as `os` says and as its files are run
    # (one may be a link to the other: `libs`)
    stdlib = {os.path.dirname(os.__file__), os.path.dirname(threading.Thread.run.__code__.co_filename)}
    stdlib = [d.replace("\\", "/") + "/" for d in stdlib | {os.path.realpath(d) for d in stdlib}]

    def kind_of(f):
        # 0 the program's own, 1 a package's, 2 a call out of the standard
        # library's, 3 its waiting for another thread, 4 the rest of it;
        # the package's name; and what being there is
        code = f.f_code
        k = kinds.get(code)
        if k is None:
            p = code.co_filename.replace("\\", "/")
            if own(f):
                k = (0, None, UNSAID)
            elif "site-packages/" in p or "dist-packages/" in p:
                rest = p.rpartition("-packages/")[2]
                does = CLIENT if rest in MAKERS and code.co_name in MAKES else UNSAID
                k = (1, rest.partition("/")[0].partition(".")[0], does)
            elif p.startswith("<frozen importlib"):
                k = (4, None, LOADING)
            else:
                rest = next((p[len(d) :] for d in stdlib if p.startswith(d)), p)
                does = CHILDREN if rest.startswith(CHILD) else NETWORK if rest.startswith(NET) else THREADS if rest.startswith(ASLEEP) else UNSAID
                k = (2 if rest.startswith(CALLS) else 3 if rest.startswith(ASLEEP) else 4, None, does)
            kinds[code] = k
        return k

    def asleep(f):
        # whether the call a frame is in is one of `sleep`: read once for
        # each place, from the source
        code, i = f.f_code, f.f_lasti
        said = sleeps.get((code, i))
        if said is None:
            said = False
            try:
                import linecache

                line, a, b = f.f_lineno, 0, None
                if hasattr(code, "co_positions"):
                    line, _, a, b = list(code.co_positions())[i // 2]
                text = linecache.getline(code.co_filename, line).encode()[a:b]
                said = text.partition(b"(")[0].strip().endswith(b"sleep") or (b is None and b"sleep(" in text)
            except Exception:
                pass
            if len(sleeps) >= 4096:
                sleeps.clear()
            sleeps[(code, i)] = said
        return said

    def napping(f):
        # whether the event loop a thread waits in waits for an
        # `asyncio.sleep`: the next thing it has to do at a time is to end one
        for _ in range(4):
            if f is None:
                return False
            if f.f_code.co_name == "_run_once":
                try:
                    timer = f.f_locals["self"]._scheduled[0]
                    return getattr(timer._callback, "__name__", "") == "_set_result_unless_cancelled"
                except Exception:
                    return False
            f = f.f_back
        return False

    def look(me):
        # the main thread's own line and what it does there, and the lines
        # inside a call that may be sending: a package's or the standard
        # library's first, else a line that is itself running (a call
        # straight into C looks so)
        at, does, inside, running = None, UNSAID, set(), set()
        for thread, top in sys._current_frames().items():
            if thread == me:
                continue
            f, first, deep, package, doing = top, None, 0, None, UNSAID
            while f is not None and deep < 400:
                k, name, is_ = kind_of(f)
                package = name or package
                if k == 0:
                    break
                # (loading a module is that whatever its code calls; a
                # pool's wait for a thread is one for its processes; so
                # is making a client: the outer of the two)
                if is_ in (LOADING, CLIENT) or (is_ > doing and doing != LOADING):
                    doing = is_
                # a package's call that waits for its own thread is its call
                if first is None or k == 1 or (k == 2 and first != 1):
                    first = k
                f, deep = f.f_back, deep + 1
            if thread == main:
                slept = asleep(top) if doing == UNSAID else doing == THREADS and napping(top)
                does = SLEEPING if slept else doing
            if f is None or deep >= 400:
                continue
            said, way = place(f), path(f)
            if package == "duckdb" and first == 1 and f.f_code.co_filename not in read:
                read.add(f.f_code.co_filename)
                reads_s3(f)
            if thread == main:
                at = (said, way)
            if first in (1, 2):
                inside.add((said + " via " + package if package else said, way))
            elif first is None:
                running.add((said, way))
        return at, does, inside or running

    # the processor's time of every thread but the one that looks: what is
    # used of a stretch says whether the program computed in it (where the
    # clock is coarse, of a longer one)
    own_clock = getattr(time, "thread_time", None) or (lambda: 0.0)

    def used():
        return time.process_time() - own_clock()

    COARSE = 2 * time.get_clock_info("process_time").resolution

    class State:
        thread = None

    state = State()

    def loop(wake, done):
        me = get_ident()
        look(me)  # what it reads once, before it is timed
        names, fresh, spans = {}, [], []
        out, base, last, wrote, size = None, now(), None, clock(), 0
        doing = []

        def index(said):
            if said not in names:
                names[said] = len(names)
                fresh.append(said)
            return names[said]

        def span(a, b, seen):
            spans.append([a, b, seen[0], seen[1]])
            doing.append(seen[2])

        def quoted(said):
            return '"' + said.replace("\\", "\\\\").replace('"', '\\"') + '"'

        def write():
            nonlocal out, fresh, spans, doing, base, size
            if not spans:
                return
            if out is None:
                path = os.path.join(folder, "%d-%x.places" % (os.getpid(), int(base * 1e6)))
                out = os.open(path, os.O_CREAT | os.O_WRONLY | os.O_APPEND, 0o600)
            line = '{"places":{"pid":%d,"time":%d,"known":%d,"names":[%s],"paths":[%s],"at":[%s],"doing":[%s]}}\n' % (
                os.getpid(),
                int(base * 1e6),
                len(names) - len(fresh),
                ",".join(quoted(n) for n, _ in fresh),
                ",".join('""' if w is None or n.partition(" via ")[0] == w else quoted(w) for n, w in fresh),
                ",".join("[%d,%d,%d,%d]" % tuple(s) for s in spans),
                ",".join("%d" % d for d in doing),
            )
            line = line.encode("ascii", "replace")
            os.write(out, line)
            size += len(line)
            fresh, spans, doing = [], [], []

        cpu, since, busy, before = used(), clock(), False, 0
        try:
            while size < LONGEST:
                a = clock()
                t = int((now() - base) * 1e6)
                # half its time or more on a processor is computing
                if a - since >= COARSE:
                    c = used()
                    busy, cpu, since = (c - cpu) * 2 >= a - since > 0, c, a
                # (it held its interpreter, and could not be looked at: at
                # the line it was)
                if busy and last and last[2] not in (COMPUTING, LOADING, CLIENT) and t - before > 50000:
                    last = last[:2] + (COMPUTING,)
                    span(before, t, last)
                before = t
                at, does, calls = look(me)
                # (one line reached in two ways is one)
                calls = {c[0]: c for c in calls}
                seen = (
                    -1 if at is None else index(at),
                    -1 if not calls else -2 if len(calls) > 1 else index(next(iter(calls.values()))),
                    COMPUTING if busy and does not in (LOADING, CLIENT) else does,
                )
                if seen == last and spans:
                    spans[-1][1] = t
                else:
                    span(t, t, seen)
                    last = seen
                b = clock()
                if b - wrote >= (WRITE if len(spans) > 1 else 20 * WRITE):
                    write()
                    wrote = b
                if wake.acquire(timeout=min(max(EVERY, (b - a) * SHARE), 10 * EVERY)):
                    break
            write()
        except Exception:
            pass
        finally:
            if out is not None:
                os.close(out)
            done.release()

    def start():
        wake, done = lock(), lock()
        wake.acquire()
        done.acquire()
        state.thread = (wake, done)
        _thread.start_new_thread(loop, (wake, done))

    def stop():
        if state.thread:
            (wake, done), state.thread = state.thread, None
            wake.release()
            done.acquire(timeout=0.5)

    def after_fork():
        nonlocal main
        main = get_ident()
        start()

    class Begins:
        # the program's first import past the standard library
        def find_spec(self, name, path=None, target=None):
            top = name.partition(".")[0]
            if top in sys.stdlib_module_names or top in ("sitecustomize", "usercustomize"):
                return None
            try:
                sys.meta_path.remove(self)
            except ValueError:
                return None
            try:
                import atexit

                # none of it runs while the program forks (a fork with a
                # thread running is warned of), and each fork has its own
                if hasattr(os, "register_at_fork"):
                    os.register_at_fork(before=stop, after_in_parent=start, after_in_child=after_fork)
                atexit.register(stop)
                start()
            except Exception:
                pass
            return None

    sys.meta_path.insert(0, Begins())


def _sonde_chain():
    # the program's own sitecustomize, which this one shadows
    import importlib.machinery
    import importlib.util

    here = os.path.dirname(os.path.abspath(__file__))
    rest = [p for p in sys.path if os.path.abspath(p or ".") != here]
    spec = importlib.machinery.PathFinder.find_spec("sitecustomize", rest)
    if spec and spec.origin and os.path.dirname(os.path.abspath(spec.origin)) != here:
        mod = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(mod)


try:
    _sonde_hook()
except Exception:
    pass
_sonde_chain()

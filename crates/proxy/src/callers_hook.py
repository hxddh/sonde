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
# sonde reads the header and never forwards it to the store.
#
# For any other client (one underneath C++ or Rust: Arrow, Polars, Delta,
# Lance), it looks at where the program is every few milliseconds
# (`_sonde_look`) and writes it to the file sonde names in SONDE_PROGRAM:
# the program's own line, and the one inside a package's call. sonde puts a
# request to the line the program was at when it was sent. It takes 2% of
# the program's time at most, starts when the program first imports
# something of its own or a package's, and never runs without sonde.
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
        lib.append(tuple(sorted({d.replace("\\", "/") for d in dirs if d}, key=len, reverse=True)))
        return lib[0]

    def shown_of(f):
        p = f.f_code.co_filename.replace("\\", "/")
        try:
            shown = os.path.relpath(p)
        except ValueError:
            shown = p
        if shown.startswith(".."):
            shown = p
        # one separator on every system (Windows' relpath gives backslashes)
        shown = shown.replace("\\", "/")
        at = "%s:%d %s" % (shown, f.f_lineno, f.f_code.co_name)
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

    # only requests to sonde carry the header: never one to another store
    def to_sonde(url):
        from urllib.parse import urlsplit

        try:
            endpoint = urlsplit(os.environ.get("AWS_ENDPOINT_URL", ""))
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
                at = place()
            except Exception:
                at = None
            if at is None:
                return submit(self, fn, *args, **kwargs)

            def under(*a, **k):
                before = getattr(local, "place", None)
                local.place = at
                try:
                    return fn(*a, **k)
                finally:
                    local.place = before

            return submit(self, under, *args, **kwargs)

        ThreadPoolExecutor.submit = sonde_submit

    class Loader:
        def __init__(self, inner):
            self.inner = inner

        def __getattr__(self, name):
            return getattr(self.inner, name)

        def create_module(self, spec):
            return self.inner.create_module(spec)

        def exec_module(self, module):
            self.inner.exec_module(module)
            try:
                patch_session(module)
            except Exception:
                pass

    class Finder:
        # waits for botocore.session to be imported, then patches it once
        def find_spec(self, name, path=None, target=None):
            if name != "botocore.session":
                return None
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
            spec.loader = Loader(spec.loader)
            return spec

    sys.meta_path.insert(0, Finder())
    folder = os.environ.get("SONDE_PROGRAM")
    if folder and hasattr(sys, "_current_frames") and hasattr(sys, "stdlib_module_names"):
        _sonde_look(folder, own, place)


def _sonde_look(folder, own, place):
    import _thread
    import time

    # as they are now: a program that patches them (gevent) patches its own
    now, clock, lock, get_ident = time.time, time.perf_counter, _thread.allocate_lock, _thread.get_ident
    EVERY, SHARE, WRITE, LONGEST = 0.002, 50, 0.1, 64 << 20
    ASLEEP = ("asyncio/", "selectors.py", "threading.py", "queue.py", "concurrent/")
    CALLS = ("subprocess.py", "http/", "urllib/", "socket.py", "ssl.py")
    main = get_ident()
    kinds = {}

    def kind_of(f):
        # 0 the program's own, 1 a package's, 2 a call out of the standard
        # library's, 3 its waiting for another thread, 4 the rest of it;
        # and the package's name
        code = f.f_code
        k = kinds.get(code)
        if k is None:
            p = code.co_filename.replace("\\", "/")
            if own(f):
                k = (0, None)
            elif "site-packages/" in p or "dist-packages/" in p:
                k = (1, p.rpartition("-packages/")[2].partition("/")[0].partition(".")[0])
            else:
                here = os.path.dirname(os.__file__).replace("\\", "/") + "/"
                rest = p[len(here) :] if p.startswith(here) else p
                k = (2 if rest.startswith(CALLS) else 3 if rest.startswith(ASLEEP) else 4, None)
            kinds[code] = k
        return k

    def look(me):
        # the main thread's own line, and the lines inside a call that may
        # be sending: a package's or the standard library's first, else a
        # line that is itself running (a call straight into C looks so)
        at, inside, running = None, set(), set()
        for thread, f in sys._current_frames().items():
            if thread == me:
                continue
            first, deep, package = None, 0, None
            while f is not None and deep < 400:
                k, name = kind_of(f)
                package = name or package
                if k == 0:
                    break
                # a package's call that waits for its own thread is its call
                if first is None or k == 1 or (k == 2 and first != 1):
                    first = k
                f, deep = f.f_back, deep + 1
            else:
                continue
            said = place(f)
            if thread == main:
                at = said
            if first in (1, 2):
                inside.add(said + " via " + package if package else said)
            elif first is None:
                running.add(said)
        return at, inside or running

    class State:
        thread = None

    state = State()

    def loop(wake, done):
        me = get_ident()
        look(me)  # what it reads once, before it is timed
        names, fresh, spans = {}, [], []
        out, base, last, wrote, size = None, now(), None, clock(), 0

        def index(said):
            if said not in names:
                names[said] = len(names)
                fresh.append(said)
            return names[said]

        def quoted(said):
            return '"' + said.replace("\\", "\\\\").replace('"', '\\"') + '"'

        def write():
            nonlocal out, fresh, spans, base, size
            if not spans:
                return
            if out is None:
                path = os.path.join(folder, "%d-%x.places" % (os.getpid(), int(base * 1e6)))
                out = os.open(path, os.O_CREAT | os.O_WRONLY | os.O_APPEND, 0o600)
            line = '{"places":{"pid":%d,"time":%d,"known":%d,"names":[%s],"at":[%s]}}\n' % (
                os.getpid(),
                int(base * 1e6),
                len(names) - len(fresh),
                ",".join(quoted(n) for n in fresh),
                ",".join("[%d,%d,%d,%d]" % tuple(s) for s in spans),
            )
            line = line.encode("ascii", "replace")
            os.write(out, line)
            size += len(line)
            fresh, spans = [], []

        try:
            while size < LONGEST:
                a = clock()
                t = int((now() - base) * 1e6)
                at, calls = look(me)
                seen = (
                    -1 if at is None else index(at),
                    -1 if not calls else -2 if len(calls) > 1 else index(next(iter(calls))),
                )
                if seen == last and spans:
                    spans[-1][1] = t
                else:
                    spans.append([t, t, seen[0], seen[1]])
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

# sleeps in an event loop, then waits there for a thread (callers.rs): two states of a program, not one
# (with a folder named, the standard library is said to be there, a link to where it is: Homebrew's Python)
import asyncio
import os
import sys
import sysconfig
import threading
import time

if len(sys.argv) > 1:
    # (put in place before it is asked: asking may itself begin the look)
    get_paths = sysconfig.get_paths
    sysconfig.get_paths = lambda *a, **k: get_paths(*a, **k) | {"stdlib": sys.argv[1], "platstdlib": sys.argv[1]}
    os.symlink(os.path.dirname(threading.__file__), sys.argv[1])

import callers_lib  # noqa: F401 (the look begins with the first import past the standard library)


async def main():
    await asyncio.sleep(0.4)
    ready = asyncio.Event()
    loop = asyncio.get_running_loop()

    def later():
        time.sleep(0.4)
        loop.call_soon_threadsafe(ready.set)

    threading.Thread(target=later).start()
    await ready.wait()


asyncio.run(main())

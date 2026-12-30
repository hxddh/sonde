# sleeps in an event loop, then waits there for a thread (callers.rs): two states of a program, not one
import asyncio
import threading
import time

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

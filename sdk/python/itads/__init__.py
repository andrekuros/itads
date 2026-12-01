"""ITA-DS Python SDK — talk to ITA-DS (ITA Drone Suite) and write plugins.

Client (scripts, notebooks, tests)::

    import asyncio, itads

    async def main():
        async with itads.connect() as gs:                 # ws://127.0.0.1:8080/api/v1/ws
            print(await gs.call("telemetry.vehicles"))
            await gs.call("flight.arm", sysid=1)
            async for ev in gs.events("telemetry.state"):  # live stream
                print(ev["sysid"], ev["d"].get("alt_rel"))

    asyncio.run(main())

Plugin (methods other plugins / the UI / REST can call, event handlers)::

    from itads import Plugin

    p = Plugin("hello", "Hello", description="Says hello")

    @p.method("Greets someone", name="string: who to greet")
    async def greet(name="world"):
        return {"text": f"hello {name}"}

    @p.on("telemetry.state")
    async def state(ev):
        ...

    p.run()   # ITA-DS starts it from plugin.toml; ITADS_URL tells it where to connect

Only dependency: ``websockets`` (``pip install websockets``).
"""

from __future__ import annotations

import asyncio
import inspect
import json
import os
import sys
import time
import typing
from typing import Any, AsyncIterator, Awaitable, Callable

import websockets

__all__ = ["Client", "connect", "Plugin", "CallError", "DEFAULT_URL"]
__version__ = "0.3.0"

DEFAULT_URL = "ws://127.0.0.1:8080/api/v1/ws"


class CallError(RuntimeError):
    """A method call failed; ``str(e)`` is the message from ITA-DS."""


def _match(pattern: str, topic: str) -> bool:
    if pattern in ("*", "**") or pattern == topic:
        return True
    if pattern.endswith(".*") or pattern.endswith(".**"):
        return topic.startswith(pattern.rsplit(".", 1)[0] + ".")
    if pattern.startswith("*."):
        return topic.endswith(pattern[1:])
    return False


class Client:
    """Connection to ITA-DS: calls, events, publishing, MAVLink."""

    def __init__(self, url: str | None = None, token: str | None = None):
        self.url = url or os.environ.get("ITADS_URL", DEFAULT_URL)
        self.token = token or os.environ.get("ITADS_TOKEN")
        self._ws = None
        self._next = 1
        self._pending: dict[int, asyncio.Future] = {}
        self._queues: list[tuple[list[str], asyncio.Queue]] = []
        self._handlers: list[tuple[str, Callable]] = []
        self._call_handler: Callable[[dict], Awaitable[None]] | None = None
        self._reader: asyncio.Task | None = None
        self.hello: dict = {}
        self.state: dict[int, dict] = {}  # latest telemetry.state per sysid (when subscribed)

    async def __aenter__(self) -> "Client":
        await self.open()
        return self

    async def __aexit__(self, *exc) -> None:
        await self.close()

    async def open(self) -> None:
        url = self.url + (("&" if "?" in self.url else "?") + "token=" + self.token if self.token else "")
        self._ws = await websockets.connect(url, max_size=None)
        self.hello = json.loads(await self._ws.recv())
        self._reader = asyncio.create_task(self._read())

    async def close(self) -> None:
        if self._reader:
            self._reader.cancel()
        if self._ws:
            await self._ws.close()

    async def _send(self, obj: dict) -> None:
        await self._ws.send(json.dumps(obj))

    async def _read(self) -> None:
        try:
            async for raw in self._ws:
                m = json.loads(raw)
                t = m.get("type")
                if t == "reply":
                    f = self._pending.pop(m.get("id"), None)
                    if f and not f.done():
                        f.set_result(m) if m.get("ok") else f.set_exception(CallError(m.get("error")))
                elif t == "event":
                    topic, data = m["topic"], m.get("data")
                    if topic == "telemetry.state" and isinstance(data, dict):
                        self.state.setdefault(data["sysid"], {}).update(data["d"])
                    ev = dict(data, topic=topic) if isinstance(data, dict) else {"topic": topic, "data": data}
                    for pats, q in self._queues:
                        if any(_match(p, topic) for p in pats):
                            q.put_nowait(ev)
                    for pat, fn in self._handlers:
                        if _match(pat, topic):
                            r = fn(ev)
                            if inspect.isawaitable(r):
                                asyncio.create_task(r)
                elif t == "call" and self._call_handler:
                    asyncio.create_task(self._call_handler(m))
        except websockets.ConnectionClosed:
            pass
        finally:
            for f in self._pending.values():
                if not f.done():
                    f.set_exception(CallError("connection closed"))

    async def call(self, method: str, timeout: float = 60, **params: Any) -> Any:
        """Calls ``plugin.method`` and returns its result (raises CallError)."""
        i = self._next
        self._next += 1
        f = asyncio.get_running_loop().create_future()
        self._pending[i] = f
        await self._send({"type": "call", "id": i, "method": method, "params": params})
        m = await asyncio.wait_for(f, timeout)
        return m.get("result")

    async def send(self, method: str, **params: Any) -> None:
        """Fire-and-forget call (no reply), e.g. flight.manual_control at 25 Hz."""
        await self._send({"type": "call", "id": 0, "method": method, "params": params})

    async def subscribe(self, *topics: str) -> None:
        await self._send({"type": "subscribe", "id": 0, "topics": list(topics)})

    async def publish(self, topic: str, data: Any) -> None:
        await self._send({"type": "publish", "topic": topic, "data": data})

    async def send_mavlink(self, message: dict, sysid: int | None = None) -> None:
        """Sends any MAVLink message, in the JSON form shown by the MAVLink inspector,
        e.g. {"type": "VISION_POSITION_ESTIMATE", "usec": 0, "x": 1.0, ...}."""
        i = self._next
        self._next += 1
        f = asyncio.get_running_loop().create_future()
        self._pending[i] = f
        await self._send({"type": "send_mavlink", "id": i, "sysid": sysid, "message": message})
        await asyncio.wait_for(f, 10)

    def on(self, topic: str, fn: Callable[[dict], Any]) -> None:
        """Registers ``fn(event)`` for a topic pattern (also call subscribe())."""
        self._handlers.append((topic, fn))

    async def events(self, *topics: str) -> AsyncIterator[dict]:
        """Async iterator over events matching the topic patterns."""
        q: asyncio.Queue = asyncio.Queue()
        entry = (list(topics), q)
        self._queues.append(entry)
        await self.subscribe(*topics)
        try:
            while True:
                yield await q.get()
        finally:
            self._queues.remove(entry)

    async def wait_for(self, sysid: int, cond: Callable[[dict], bool], timeout: float = 60, what: str = "") -> dict:
        """Waits until ``cond(telemetry_state)`` holds for a vehicle (needs telemetry.state subscribed)."""
        t0 = time.time()
        while time.time() - t0 < timeout:
            s = self.state.get(sysid, {})
            if s and cond(s):
                return s
            await asyncio.sleep(0.2)
        raise TimeoutError(f"timeout waiting for {what or cond}")


def connect(url: str | None = None, token: str | None = None) -> Client:
    """``async with itads.connect() as gs: ...``"""
    return Client(url, token)


class Plugin:
    """An external ITA-DS plugin. Decorate methods and event handlers, then ``run()``."""

    def __init__(self, id: str | None = None, name: str = "", description: str = "", version: str = "0.1.0", ui: str | None = None):
        self.id = id or os.environ.get("ITADS_PLUGIN_ID") or "plugin"
        self.name = name or self.id
        self.description = description
        self.version = version
        self.ui = ui
        self.publishes: list[str] = []
        self._methods: dict[str, tuple[Callable, dict]] = {}
        self._events: list[tuple[str, Callable]] = []
        self._startup: list[Callable] = []
        self.client: Client | None = None

    def method(self, description: str = "", **param_docs: str):
        """Exposes a function as ``<plugin>.<function name>``. Parameters come from its
        signature; document them as ``name="type: description"``."""

        def deco(fn: Callable):
            params = []
            for n, p in inspect.signature(fn).parameters.items():
                doc = param_docs.get(n, "")
                ty, _, d = doc.partition(":") if ":" in doc else ("", "", doc)
                ann = p.annotation
                kinds = {int: "integer", float: "number", str: "string", bool: "boolean", list: "array", dict: "object"}
                cands = [a for a in (typing.get_args(ann) or (ann,)) if a in kinds]  # Optional[float] -> float
                ty = ty.strip() or (kinds[cands[0]] if cands else "string")
                params.append({"name": n, "type": ty, "required": p.default is inspect.Parameter.empty, "description": d.strip()})
            self._methods[fn.__name__] = (fn, {"name": fn.__name__, "description": description or (fn.__doc__ or "").strip(), "params": params})
            return fn

        return deco

    def on(self, topic: str):
        """Handles events on a topic pattern: ``@p.on("telemetry.state")``."""

        def deco(fn: Callable):
            self._events.append((topic, fn))
            return fn

        return deco

    def on_start(self, fn: Callable):
        """Runs ``fn()`` after each (re)connection, e.g. to start background loops."""
        self._startup.append(fn)
        return fn

    # helpers available inside handlers
    async def call(self, method: str, **params: Any) -> Any:
        return await self.client.call(method, **params)

    async def publish(self, topic: str, data: Any) -> None:
        await self.client.publish(topic, data)

    async def text(self, sysid: int, text: str, severity: int = 6) -> None:
        """Shows a message in the UI's vehicle message log (``vehicle.text``)."""
        await self.publish("vehicle.text", {"sysid": sysid, "compid": 0, "severity": severity, "text": text, "time": time.time(), "source": self.id})

    async def _dispatch(self, m: dict) -> None:
        fn = self._methods.get(m.get("method"), (None,))[0]
        try:
            if fn is None:
                raise CallError(f"unknown method {self.id}.{m.get('method')}")
            r = fn(**(m.get("params") or {}))
            if inspect.isawaitable(r):
                r = await r
            await self.client._send({"type": "result", "id": m["id"], "ok": True, "result": r})
        except Exception as e:  # report every failure to the caller
            await self.client._send({"type": "result", "id": m["id"], "ok": False, "error": str(e) or type(e).__name__})

    async def serve(self, url: str | None = None, token: str | None = None) -> None:
        """Connects, registers and serves until cancelled; reconnects if ITA-DS restarts.
        A plugin started by ITA-DS (ITADS_PLUGIN_ID set) exits when ITA-DS has been gone
        for 30 s, so closing the ground station never leaves orphan plugins behind."""
        managed = "ITADS_PLUGIN_ID" in os.environ
        lost_since = None
        while True:
            try:
                self.client = Client(url, token)
                self.client._call_handler = self._dispatch
                await self.client.open()
                for pat, fn in self._events:
                    self.client.on(pat, fn)
                manifest = {"id": self.id, "name": self.name, "description": self.description, "version": self.version, "methods": [m for _, m in self._methods.values()], "publishes": self.publishes}
                if self.ui:
                    manifest["ui"] = self.ui
                await self.client._send({"type": "register", "id": 0, "plugin": manifest})
                if self._events:
                    await self.client.subscribe(*{p for p, _ in self._events})
                print(f"[{self.id}] registered with ITA-DS at {self.client.url}", flush=True)
                for fn in self._startup:
                    r = fn()
                    if inspect.isawaitable(r):
                        asyncio.create_task(r)
                lost_since = None
                await self.client._reader
            except (OSError, websockets.WebSocketException) as e:
                print(f"[{self.id}] connection problem: {e}; retrying", file=sys.stderr, flush=True)
            lost_since = lost_since or time.time()
            if managed and time.time() - lost_since > 30:
                print(f"[{self.id}] ITA-DS is gone; exiting", file=sys.stderr, flush=True)
                return
            await asyncio.sleep(2)

    def run(self) -> None:
        try:
            asyncio.run(self.serve())
        except KeyboardInterrupt:
            pass

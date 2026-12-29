// sonde: names the place in the program that sent each S3 request.
//
// Loaded with NODE_OPTIONS=--require by `sonde run` (unless --no-callers) and
// the app's "Name the code", only then. For the AWS SDK for JavaScript v3 it adds one
// header to each request to sonde, before it is signed: x-sonde-caller:
// <file>:<line> <function>, the first frame of the program's own code (not
// Node's, not an installed package's), then ` < ` and the own frame that
// called it (a wrapper's caller when in another file; when in its own, then
// ` < ` and the first own frame further out in another file). Two more say
// the whole way to it (x-sonde-path: every own frame, innermost first) and
// which of the program's processes sent it (x-sonde-pid). sonde reads them
// and never forwards them to the store.
//
// It says too which client sent signed S3 requests to a store that is not
// sonde, at which line, once each: those are not in the run, and the run
// says so (`gone`).
//
// Where the program is between its requests is read from V8's own CPU
// profile, taken a second at a time or longer and written, as the Python
// hook writes it, to the file sonde names in SONDE_PROGRAM. It says what
// computed and at which line, what was loading and which call waited for a
// child process; of the time the event loop slept, not what for: V8 does not
// know. A program in CommonJS (require) or in ES modules (import) is
// named; nothing else changes, and nothing here may stop the program.
"use strict";

(function sondeCallers() {
  let endpoint;
  try {
    endpoint = new URL(process.env.AWS_ENDPOINT_URL || "");
  } catch {
    return;
  }
  const path = require("node:path");
  const { fileURLToPath } = require("node:url");
  const { AsyncLocalStorage } = require("node:async_hooks");
  const Module = require("node:module");
  const here = __filename;
  const at = new AsyncLocalStorage();

  // the program's own code: not Node's, not a package's, not this file
  const own = (file) => file && file !== here && !file.startsWith("node:") && !/^internal[\\/]/.test(file) && !/[\\/]node_modules[\\/]/.test(file);

  // a frame of the stack as file, line and function: `at fn (file:1:2)`,
  // `at file:1:2`, and an async function's `at async file:///…:1:2` (its
  // `async ` is no part of the file)
  function frame(line) {
    const m = /^\s*at (?:async )?(?:(.+?) \()?(.+?):(\d+):\d+\)?$/.exec(line);
    if (!m) return null;
    let file = m[2];
    if (file.startsWith("file://")) {
      try {
        file = fileURLToPath(file);
      } catch {
        return null;
      }
    }
    return { file, line: m[3], fn: m[1] };
  }

  function shownOf(f) {
    let shown = path.relative(process.cwd(), f.file);
    if (!shown || shown.startsWith("..") || path.isAbsolute(shown)) shown = f.file;
    // one separator on every system
    shown = shown.split(path.sep).join("/");
    const fn = (f.fn || "<anonymous>").replace(/^async /, "").replace(/^new /, "");
    // a header is ASCII: anything else is written as ?
    return `${shown}:${f.line} ${fn}`.replace(/[^\x20-\x7e]/g, "?").slice(0, 200);
  }

  // the first frame of the program's own code, then ` < ` and the own frame
  // that called it: in another file, a wrapper's caller; in its own file,
  // that one and then the first own frame further out in another file, only
  // said (the place stays the first: a loop over it is in its file)
  function place() {
    const frames = String(new Error().stack || "")
      .split("\n")
      .slice(1)
      .map(frame)
      .filter((f) => f && own(f.file));
    const at = named(frames);
    return at && { at, way: frames.map(shownOf).join(" < ").slice(0, 4000) };
  }

  function named(frames) {
    let first = null;
    let next = null;
    for (const f of frames) {
      if (!first) {
        first = f;
        continue;
      }
      if (!next) {
        if (f.file !== first.file) return `${shownOf(first)} < ${shownOf(f)}`;
        next = f;
        continue;
      }
      if (f.file !== first.file) return `${shownOf(first)} < ${shownOf(next)} < ${shownOf(f)}`;
    }
    return first ? shownOf(first) : null;
  }

  // only requests to sonde carry the header: never one to another store
  const toSonde = (req) => {
    try {
      const host = String(req.hostname || "");
      const port = String(req.port || (req.protocol === "https:" ? 443 : 80));
      const want = endpoint.port || (endpoint.protocol === "https:" ? "443" : "80");
      return port === want && (host === endpoint.hostname || host.endsWith(`.${endpoint.hostname}`));
    } catch {
      return false;
    }
  };

  const middleware = (next) => async (args) => {
    try {
      const p = at.getStore();
      const req = args && args.request;
      if (p && req && req.headers && toSonde(req)) {
        req.headers["x-sonde-caller"] = p.at;
        req.headers["x-sonde-pid"] = String(process.pid);
        if (p.way !== p.at) req.headers["x-sonde-path"] = p.way;
      }
    } catch {
      // the request goes as it was
    }
    return next(args);
  };

  const patched = new WeakSet();
  function patch(Client) {
    if (typeof Client !== "function" || !Client.prototype || typeof Client.prototype.send !== "function" || patched.has(Client)) return;
    patched.add(Client);
    const send = Client.prototype.send;
    Client.prototype.send = function sondeSend(...args) {
      try {
        if (this && this.middlewareStack && !this.__sondeCaller) {
          this.middlewareStack.add(middleware, { step: "build", name: "sondeCaller", override: true });
          Object.defineProperty(this, "__sondeCaller", { value: true });
        }
        const p = place();
        if (p) return at.run(p, () => send.apply(this, args));
      } catch {
        // as if this file were not here
      }
      return send.apply(this, args);
    };
  }

  // Every v3 client is a smithy Client: @smithy/core/client's (newer SDKs),
  // @smithy/smithy-client's before, @aws-sdk/smithy-client's in the oldest.
  // Node loads the SDK as CommonJS whichever way the program takes it (its
  // packages' `node` export, or `main`), so each file of it passes through
  // Module.prototype.load: on `require`, and on an ES module's `import` of
  // one, which never goes through Module._load.
  const CLIENT = /[\\/]@(?:smithy|aws-sdk)[\\/](?:smithy-client|core[\\/]dist-cjs[\\/]submodules[\\/]client)[\\/]/;
  const load = Module.prototype.load;
  Module.prototype.load = function sondeLoad(filename) {
    const done = load.apply(this, arguments);
    try {
      if (CLIENT.test(String(filename)) && this.exports) patch(this.exports.Client);
    } catch {
      // the module is what it was
    }
    return done;
  };

  // what goes to a store that is not sonde: Node says each request it sends
  // on its diagnostics channels (node:http's clients, and fetch's)
  const said = new Set();
  function where() {
    // (Node's own frames are above the program's here)
    const limit = Error.stackTraceLimit;
    Error.stackTraceLimit = 50;
    const p = at.getStore() || place();
    Error.stackTraceLimit = limit;
    return p;
  }
  // (a request is said to start once its socket is there, no line of the
  // program's on the stack: the line that made it is kept until then)
  const made = new WeakMap();
  function gone(agent, host, p) {
    const line = (p && p.at) || "";
    const key = `${agent} ${host} ${line}`;
    if (said.has(key) || said.size >= 64) return;
    said.add(key);
    const places = { pid: process.pid, time: Date.now() * 1000, elsewhere: [{ agent: agent.slice(0, 300), host: host.slice(0, 300), at: line }] };
    require("node:fs").appendFileSync(path.join(process.env.SONDE_PROGRAM, `${process.pid}-elsewhere.places`), `${JSON.stringify({ places })}\n`);
  }
  // whether a request is an S3 one that goes to another store: its host
  function another(host, protocol, authorization, url) {
    if (!String(authorization || "").includes("/s3/aws4_request") && !/%2Fs3%2Faws4_request/i.test(String(url || ""))) return null;
    const u = new URL(`${protocol}//${host}`);
    const local = u.hostname === "localhost" ? "127.0.0.1" : u.hostname;
    return toSonde({ hostname: local, port: u.port, protocol }) ? null : u.host;
  }
  if (process.env.SONDE_PROGRAM) {
    try {
      const { subscribe } = require("node:diagnostics_channel");
      subscribe("http.client.request.created", ({ request: r }) => {
        try {
          if (another(String(r.getHeader("host") || r.host), r.protocol, r.getHeader("authorization"), r.path)) made.set(r, where());
        } catch {
          // as below
        }
      });
      subscribe("http.client.request.start", ({ request: r }) => {
        try {
          const to = another(String(r.getHeader("host") || r.host), r.protocol, r.getHeader("authorization"), r.path);
          if (to) gone(String(r.getHeader("user-agent") || ""), to, made.get(r) || where());
        } catch {
          // the request goes as it was
        }
      });
      subscribe("undici:request:create", ({ request: r }) => {
        try {
          const o = new URL(r.origin);
          const list = Array.isArray(r.headers) ? r.headers : String(r.headers || "").split(/: |\r\n/);
          const of = (name) => list.find((_, i) => i % 2 === 1 && String(list[i - 1]).toLowerCase() === name);
          const to = another(o.host, o.protocol, of("authorization"), r.path);
          if (to) gone(String(of("user-agent") || ""), to, where());
        } catch {
          // as above
        }
      });
    } catch {
      // an older Node: nothing said of it
    }
  }

  try {
    look();
  } catch {
    // the program runs unlooked at
  }

  function look() {
    const folder = process.env.SONDE_PROGRAM;
    if (!folder || !require("node:worker_threads").isMainThread) return;
    const fs = require("node:fs");
    const { Session } = require("node:inspector");
    const EVERY = 4000; // µs
    const [SHORTEST, SHARE, LONGEST] = [1000, 50, 64 << 20];
    const [UNSAID, COMPUTING, LOADING, THREADS, CHILDREN] = [0, 1, 2, 4, 6];
    const session = new Session();
    session.connect();
    const ask = (method, params) => {
      let said;
      session.post(method, params, (e, v) => {
        said = e ? null : v;
      });
      return said;
    };
    ask("Profiler.enable");
    ask("Profiler.setSamplingInterval", { interval: EVERY });
    const base = Date.now();
    const file = path.join(folder, `${process.pid}-${base.toString(16)}.places`);
    const names = new Map();
    let [size, began, out] = [0, 0, null];

    const fileOf = (url) => {
      try {
        return url.startsWith("file://") ? fileURLToPath(url) : url;
      } catch {
        return url;
      }
    };
    // what a sample's node is: what the process did there, and the
    // program's own frames that led there. (V8 knows the line a function is
    // at of the innermost alone: the others are named by where they begin.)
    function read(node, up) {
      const leaf = node.callFrame;
      if (leaf.functionName === "(idle)") return [null, UNSAID];
      let does = COMPUTING;
      const frames = [];
      for (let n = node; n; n = up.get(n.id)) {
        const c = n.callFrame;
        const file = fileOf(c.url);
        if (own(file)) {
          const line = n === node && n.positionTicks ? n.positionTicks.reduce((a, b) => (b.ticks > a.ticks ? b : a)).line : c.lineNumber + 1;
          frames.push({ file, line, fn: c.functionName });
        } else if (does === COMPUTING && !frames.length) {
          if (/^node:internal\/(?:modules|vm)\//.test(c.url)) does = LOADING;
          else if (c.url === "node:child_process" || c.url === "node:internal/child_process") does = CHILDREN;
        }
      }
      if (leaf.functionName === "wait" && !leaf.url) does = THREADS;
      // (a package's module as it is first run is loaded; the program's own
      // is run)
      if (does === COMPUTING && !frames.length) {
        for (let n = node; n; n = up.get(n.id)) if (n.callFrame.url.startsWith("node:internal/modules/")) does = LOADING;
      }
      return [frames.length ? frames.map(shownOf) : null, does];
    }

    function write(profile, from) {
      const up = new Map();
      const by = new Map(profile.nodes.map((n) => [n.id, n]));
      for (const n of profile.nodes) for (const c of n.children || []) up.set(c, n);
      const seen = new Map();
      const known = names.size;
      const fresh = [];
      const [at, doing] = [[], []];
      let t = from;
      profile.samples.forEach((id, i) => {
        const end = t + Math.max(0, (i + 1 < profile.timeDeltas.length ? profile.timeDeltas[i + 1] : EVERY) | 0);
        if (!seen.has(id)) {
          const [way, does] = read(by.get(id), up);
          let name = -1;
          if (way) {
            const said = way.slice(0, 24).join(" < ");
            if (!names.has(said)) {
              names.set(said, names.size);
              fresh.push([way[0], said]);
            }
            name = names.get(said);
          }
          seen.set(id, [name, does]);
        }
        const [name, does] = seen.get(id);
        const last = at[at.length - 1];
        if (last && last[2] === name && doing[doing.length - 1] === does) last[1] = end;
        else {
          at.push([t, end, name, -1]);
          doing.push(does);
        }
        t = end;
      });
      if (!at.length) return;
      if (out === null) out = fs.openSync(file, "a", 0o600);
      const places = { pid: process.pid, time: base * 1000, known, names: fresh.map((f) => f[0]), paths: fresh.map((f) => (f[0] === f[1] ? "" : f[1])), at, doing, turns: true };
      const line = `${JSON.stringify({ places })}\n`;
      size += fs.writeSync(out, line);
    }

    const start = () => {
      ask("Profiler.start");
      began = Date.now();
    };
    // a second's samples written, and the next begun: put off so long that
    // it takes no more than one part in SHARE of the time
    function turn(last) {
      const a = performance.now();
      const said = ask("Profiler.stop");
      const from = (began - base) * 1000;
      if (!last && size < LONGEST) start();
      if (said) write(said.profile, from + ((said.profile.timeDeltas[0] | 0) || 0));
      return performance.now() - a;
    }
    const again = (took) => {
      if (size < LONGEST) setTimeout(() => again(guarded(false)), Math.max(SHORTEST, took * SHARE)).unref();
    };
    function guarded(last) {
      try {
        return turn(last);
      } catch {
        return 0;
      }
    }
    start();
    process.on("exit", () => guarded(true));
    again(0);
  }
})();

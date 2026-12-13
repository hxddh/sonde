// sonde: names the place in the program that sent each S3 request.
//
// Loaded with NODE_OPTIONS=--require by `sonde run` (unless --no-callers) and
// the app's "Name the code", only then. For the AWS SDK for JavaScript v3 it adds one
// header to each request to sonde, before it is signed: x-sonde-caller:
// <file>:<line> <function>, the first frame of the program's own code (not
// Node's, not an installed package's), then ` < ` and the own frame that
// called it (a wrapper's caller when in another file; when in its own, then
// ` < ` and the first own frame further out in another file). sonde reads it
// and never forwards it to the store. A program in CommonJS (require) or in ES modules (import) is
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
    const lines = String(new Error().stack || "").split("\n").slice(1);
    let first = null;
    let next = null;
    for (const line of lines) {
      const f = frame(line);
      if (!f || !own(f.file)) continue;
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
      if (p && req && req.headers && toSonde(req)) req.headers["x-sonde-caller"] = p;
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
})();

/*
 Dev-only Spectre console probe for Node.
 Patches console methods to capture {file,line,col} and send JSONL to localhost.
 Enable by requiring this file early and setting SPECTRE=1.

 Usage:
   SPECTRE=1 node -r ./hooks/node/spectre_hook.js app.js

 Config (env):
   SPECTRE_PORT=8123
   SPECTRE_HOST=127.0.0.1
*/

/* eslint-disable no-console */
const net = require("net");
const util = require("util");

const ENABLED = process.env.SPECTRE === "1" || process.env.SPECTRE === "true";
const HOST = process.env.SPECTRE_HOST || "127.0.0.1";
const PORT = Number(process.env.SPECTRE_PORT || 8123);

function stringifyArgs(args) {
  try {
    return args
      .map((a) => {
        if (typeof a === "string") return a;
        try {
          return JSON.stringify(a);
        } catch {
          return util.inspect(a, { depth: 2, breakLength: 120 });
        }
      })
      .join(" ");
  } catch {
    return "[unserializable args]";
  }
}

function parseStackFrame(stackStr) {
  const lines = stackStr.split("\n");
  for (const line of lines) {
    const m = line.match(/\(?([\w:\\/\-\.]+):(\d+):(\d+)\)?/);
    if (m && m[1]) {
      const file = m[1];
      if (file.includes("spectre_hook.js")) continue;
      const ln = parseInt(m[2] || "1", 10);
      const col = parseInt(m[3] || "1", 10);
      return { file, line: ln, column: col };
    }
  }
  return null;
}

class JsonlClient {
  constructor(host, port) {
    this.host = host;
    this.port = port;
    this.socket = null;
    this.queue = [];
    this.connecting = false;
    this._connect();
  }
  _connect() {
    if (this.connecting || (this.socket && !this.socket.destroyed)) return;
    this.connecting = true;
    const sock = net.createConnection({ host: this.host, port: this.port });
    sock.setNoDelay(true);
    sock.on("connect", () => {
      this.socket = sock;
      this.connecting = false;
      this._flush();
    });
    const onClose = () => {
      if (this.socket === sock) this.socket = null;
      setTimeout(() => this._connect(), 200);
    };
    sock.on("error", onClose);
    sock.on("close", onClose);
  }
  _flush() {
    if (!this.socket || this.socket.destroyed) return;
    while (this.queue.length) {
      const line = this.queue.shift();
      try {
        this.socket.write(line + "\n");
      } catch {
        this.queue.unshift(line);
        this.socket.destroy();
        break;
      }
    }
  }
  send(obj) {
    try {
      const line = JSON.stringify(obj);
      this.queue.push(line);
      this._flush();
    } catch {}
  }
}

const client = ENABLED ? new JsonlClient(HOST, PORT) : null;

function wrapConsole(level, original) {
  return function (...args) {
    try {
      if (client) {
        const err = new Error();
        const frame = parseStackFrame(String(err.stack || ""));
        const message = stringifyArgs(args);
        const payload = {
          ts: Date.now(),
          level,
          message,
          file: frame && frame.file ? frame.file : "",
          line: frame && frame.line ? frame.line : 1,
          column: frame && frame.column ? frame.column : 1,
        };
        client.send(payload);
      }
    } catch {}
    try {
      return original.apply(console, args);
    } catch {}
  };
}

if (ENABLED) {
  const originals = {
    log: console.log,
    info: console.info,
    warn: console.warn,
    error: console.error,
    debug: console.debug,
  };
  console.log = wrapConsole("log", originals.log);
  console.info = wrapConsole("info", originals.info);
  console.warn = wrapConsole("warn", originals.warn);
  console.error = wrapConsole("error", originals.error);
  console.debug = wrapConsole("debug", originals.debug);
}

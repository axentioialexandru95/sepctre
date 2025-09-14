Got it—here’s a clean, opinionated plan (no code) to build “Spectre for Zed”.

# Goal

See runtime logs **near their source lines** in Zed without changing how you write `console.*` and without pausing the debugger.

# Core idea

Intercept `console.*` at runtime → enrich each log with `{file, line}` → stream to a local process → that process feeds an **LSP** which publishes **info-level diagnostics** at those locations. Zed renders them in the gutter/hover = “inline enough”.

---

# Milestones

## M1 — Narrow slice (Node only, single repo)

**Deliver:** clickable, line-anchored messages in Zed for a Node app.

1. **Runtime hook (dev-only)**
   - Patch `console.log/info/warn/error` early in app start.
   - Attach `{file, line, column, ts, level, message[]}` using `Error().stack`.
   - Send JSON lines to a localhost port (TCP/WS).

2. **Bridge process**
   - Tiny process that accepts events and forwards them to your LSP (in-proc or IPC).
   - Keep it resilient (reconnects, backpressure).

3. **LSP sidecar**
   - Maintain a per-URI ring buffer of diagnostics (e.g., max 50 per file).
   - Publish diagnostics with `severity=Information`, `source="console"`, `message`.
   - Commands: **Enable/Disable**, **Clear file**, **Clear all**.

4. **Zed extension**
   - Boots the LSP with the workspace.
   - Slash commands / keybindings: Toggle, Clear, Filter level.
   - Basic settings: max diagnostics per file, auto-clear on save (optional).

**Acceptance criteria**

- Logging `console.log('x')` in app presents a visible marker at the correct line; hovering shows message; clicking the marker keeps you on that line.

---

## M2 — Frontend (browser) support

**Deliver:** logs from React/Next/Vite show near lines in Zed during dev.

1. **Browser hook**
   - Dev-only patch for `console.*`.
   - Compute location via `Error().stack` + **sourcemap resolution**.

2. **Transport**
   - From browser → WS to the bridge (or via dev server plugin proxy to localhost).

3. **Sourcemap resolver**
   - Load and cache `.map` files.
   - Map `generated (url:line:col)` → `source file:line:col`.
   - Normalize paths to absolute FS paths so Zed matches open buffers.

**Risks & mitigations**

- **CORS / blocked WS**: proxy through dev server.
- **Inlined sourcemaps**: handle data URLs and large payloads with caching.

---

## M3 — Ergonomics & UX polish

**Deliver:** usable every day without noise.

- **Filters:** level, file globs, substring/regex.
- **Collapse/repeat dedupe:** coalesce identical messages on same line with a counter.
- **Retention:** per-file max + TTL; auto-clear on hot reload (optional).
- **Jump navigation:** prev/next console marker.
- **Copy/export:** quick copy of last N logs for a file.
- **Workspace awareness:** only show logs for files inside the current workspace.

---

## M4 — Multi-runtime + frameworks

**Deliver:** works across common stacks.

- **Node+TS**: integrate with ts-node/esbuild/register if used.
- **Next.js/Vite**: ship a tiny plugin that auto-injects the browser hook in dev.
- **SSR**: tag logs with `runtime: "server" | "client"` and show badges.
- **Edge runtimes** (optional): if you control the bundle, same browser path.

---

## M5 — Stability, performance, and safety

- **Throttling:** guard against floods (e.g., limit 200 msgs/sec, drop with a warning diagnostic).
- **Backpressure:** buffer to disk or drop strategy; never block the app.
- **Crash isolation:** app runs fine if bridge/LSP is down; hooks degrade to normal `console`.
- **Privacy switch:** “Do not emit payloads” mode (send only counts/locations).
- **Security:** limit to `localhost`; random auth token for WS if needed.

---

# Architecture notes (decisions to lock)

- **UI surface:** diagnostics are the only reliable inline-ish surface in Zed today. Don’t chase custom overlays until Zed exposes APIs.
- **Transport:** JSONL over TCP for Node; WS for browser; one bridge process per workspace.
- **Path normalization:** always absolute POSIX paths so Zed can associate with open files.
- **Line anchoring:** mark the start column; avoid spanning ranges (keeps markers tidy).

---

# Developer experience

- **Zero code churn:** hooks are injected via dev entry (Node) and dev plugin (browser).
- **One toggle:** global “Spectre: Enable/Disable” (writes to a temp file/env).
- **Discoverability:** command palette entries + minimal settings UI.
- **Telemetry (local only):** counters for dropped logs, avg CPU, queue depth (for tuning).

---

# Test plan

- **Location accuracy:** suite that asserts mapping across TS/JS, minified dev, and sourcemaps with sections.
- **Flood tests:** emit 10k logs quickly; ensure markers cap and UI stays responsive.
- **Reload semantics:** Next/Vite HMR—ensure connections re-establish cleanly and stale maps are purged.
- **Workspace edges:** monorepos, symlinks, `node_modules` logs (should be off by default).

---

# Nice-to-haves (later)

- **Inline counters as code lenses** if Zed exposes them.
- **Linking structured objects:** pretty-print JSON in hover with expand/collapse.
- **Source suppression:** per-line `// spectre: ignore` pragma.
- **Team mode:** optional file sink to share a “recent logs” pane (off by default).

---

# What can go wrong (and workarounds)

- **Sourcemaps missing/bad:** fall back to generated locations; still clickable.
- **Stack frames optimized away:** offer a `stackIdx` knob and a heuristics table per bundler.
- **Massive object logs:** truncate in hover with “open in debug console” action.
- **Path mismatches on Windows/WSL:** normalize slashes and drive letters early.

---

# Deliverables checklist

- [ ] Bridge + LSP binaries (one command to start)
- [ ] Zed extension (installs, starts/stops LSP)
- [ ] Node hook (opt-in via env)
- [ ] Browser hook + Vite/Next plugin
- [ ] Settings: enable, filters, caps, retention
- [ ] Docs: install, “how it works,” troubleshooting, perf tips

If you want, I can turn this into a GitHub project board with tasks and acceptance criteria per milestone.

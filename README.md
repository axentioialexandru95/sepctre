Spectre for Zed — M1 Slice

Goal: show runtime console logs as info-level diagnostics anchored to source lines via an LSP.

What’s included

- Rust binary `spectre` (tower-lsp + tokio): LSP over stdio with a TCP JSONL ingest.
- `hooks/node/spectre_hook.js`: Dev-only Node hook to capture `console.*` with file/line.

How to run (local dev)

- Start the LSP + bridge (Rust) manually (optional; the extension also starts it):
  - `cargo run -p spectre`
  - Optional env:
    - `SPECTRE_PORT=8123` (default)
    - `SPECTRE_HOST=127.0.0.1` (default)
    - `SPECTRE_DIAG_CAP=50`

- Patch your Node app’s console at startup:
  - `SPECTRE=1 node -r ./hooks/node/spectre_hook.js app.js`

Expected behavior

- The Node app continues to log normally to stdout/stderr.
- Each console call emits a JSON line to the bridge which publishes an LSP diagnostic at the originating file/line.

Zed integration

- Zed extension (dev) included under `zed-spectre/`:
  - Launches the `spectre` LSP on workspace open.
  - Adds commands in the palette: `Spectre: Clear All`, `Spectre: Clear Current File`.
  - Install as a dev extension:
    - In Zed, open the Command Palette → “Extensions: Install Dev Extension”, pick the `zed-spectre` folder.
    - Ensure the `spectre` binary is on your `PATH` (`cargo install --path spectre`).
  - First-open auto-setup:
    - Writes hooks to `./.spectre/` and patches `package.json` dev script.
    - Injects the client hook import into `pages/_app.{js,tsx}` if missing.
    - You can revert via `Spectre: Disable for Next.js (dev)`.

Enable for Next.js (dev)

- The extension wires Next.js dev for server and browser logs automatically.
- Use the command: `Spectre: Enable for Next.js (dev)` (or it runs on first open):
  - Writes `.spectre/spectre_hook.js` and `.spectre/spectre_browser.js` into your workspace.
  - Patches `package.json` → `scripts.dev` to prefix:
    - `SPECTRE=1 SPECTRE_HOST=127.0.0.1 SPECTRE_PORT=8123 SPECTRE_WS_PORT=8124 NEXT_PUBLIC_SPECTRE_BROWSER=1 NODE_OPTIONS="--enable-source-maps --require ./.spectre/spectre_hook.js $NODE_OPTIONS"`
  - Injects `import '../.spectre/spectre_browser.js'` into `pages/_app.{js,tsx}` if missing (creates a minimal file if needed).
- To undo: `Spectre: Disable for Next.js (dev)`.

Quick test

- Open a Next.js workspace in Zed with the extension installed.
- Run `npm run dev`.
- Add `console.log('server test')` in an API route or server component and hit it — you should see an inline marker at that line.
- Add `console.log('client test')` in a client component and navigate to the page in your browser — you should see an inline marker too.

Notes

- This affects only dev; it does not change your application code.
- The hook only patches `console.*` at runtime; if the Spectre LSP isn’t running, logging behaves normally.
- TypeScript/TSX/JSX: enabling `--enable-source-maps` ensures stack frames map back to your `.ts/.tsx/.jsx` source in dev so diagnostics anchor to the right lines.
  - Diagnostics are published via `textDocument/publishDiagnostics` with `severity=Information` and `source="console"`.
  - Until an extension is added, you can run Zed with a dev extension that starts the process, or manually validate via tooling that can speak LSP.

Notes

- Degrades safely: if the TCP bridge is not running, the hook does nothing beyond normal logging.
- Absolute file paths are used for anchoring; ensure paths resolve within your workspace for Zed to associate.

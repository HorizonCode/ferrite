# Ferrite web UI

Svelte 5 + Tailwind CSS 4 dashboard with a custom ferrite visual system.
The UI streams process events from `/api/events` and selected logs from
`/api/logs/:id`; it is compiled into static files and embedded in the
`fe-daemon` binary, so no Node.js is needed at runtime.

## Develop

The daemon always serves the embedded UI and JSON API. The Vite dev server
talks to it through the `/api` proxy configured in `vite.config.ts`:

```sh
# terminal 1: starts the daemon if needed and prints the URL + token
fe web

# terminal 2
cd web
npm install
npm run dev        # http://127.0.0.1:5173
```

## Bundle

```sh
cd web
npm run build      # writes ../crates/ferrite-assets/web
cargo build        # embeds the built files
```

`npm run check` runs `svelte-check`.

## Notes

- The production build is kept under `crates/ferrite-assets/web` so a plain
  `cargo build` works without npm. Re-run the two commands above after
  changing the UI.
- The daemon creates `~/.ferrite/web.token` on first start and always requires
  it for `/api` and both SSE streams. `fe web` prints the current token; the
  dashboard asks for it and stores it in `localStorage`, sends it as a Bearer
  header, and trades it at `POST /api/session` for an HttpOnly
  `ferrite_web_token` cookie that the SSE streams send. The token never goes in
  a URL.
- Routes: the dashboard is at `/`, JSON under `/api/processes`, actions under
  `/api/processes/:id/{start,restart,reload,stop,reset,delete}`, stdin at
  `/api/processes/:id/input` (JSON `{"line": "…"}`), and logs at
  `/api/logs/:id` (SSE: last `?lines=` lines, default 200, then live). `/api/events` (SSE) streams the process list once per
  second and on every lifecycle event, so the dashboard does not poll
  `/api/processes`.
- Settings panel: `GET /api/secrets` lists names, `POST /api/secrets` (JSON
  `{"name", "value"}`) adds one and `POST /api/secrets/delete` (JSON `{"name"}`)
  removes one. `GET /api/config` returns stored values plus every known setting
  and `POST /api/config` (JSON `{"key", "value"}`) writes one. `GET /api/doctor`
  runs the same checks as `fe doctor` and `GET /api/ports` lists declared ports
  with their state. `GET /api/logs/:id/search?grep=&lines=&errors=1` searches the
  log files; the output dialog uses it for the Find box.
- Health: every record carries a `health` object (`status`, `kind`, `target`,
  `checks`, `failures`, `restarts`, `detail`). The list shows a health chip, the
  process page shows the details, and the new-process dialog can set a check.
- The log stream opens in a dialog; the command field sends one line to the
  running app's stdin and shows the daemon's error if stdin is unavailable.

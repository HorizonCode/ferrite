# Ferrite web UI

Svelte 5 + Tailwind CSS 4 dashboard with shadcn-svelte-style components
(`src/lib/components/ui`). It is compiled into static files and embedded in the
`fe` binary; no Node.js is needed at runtime.

## Develop

The UI talks to `fe web` through the `/api` proxy configured in
`vite.config.ts`:

```sh
# terminal 1
fe web 9615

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
- When `fe web --token <token>` is used, the dashboard asks for the token and
  stores it in `localStorage`; it is sent as a Bearer header and as the `token`
  query parameter for the SSE log stream.
- Routes: the dashboard is at `/`, JSON under `/api/processes`, actions under
  `/api/processes/:id/{restart,reload,stop,delete}`, and logs at
  `/api/logs/:id` (SSE).

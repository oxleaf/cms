# Deploying to a server of your own

A server runs the same processes as any host:

- the web process: the `starter` binary, behind a reverse proxy that terminates TLS and passes the `Host` header of every site domain;
- the scheduler: `starter schedule:work`, or `* * * * * starter schedule:run` from cron;
- a queue worker: `starter queue:work`, unless `QUEUE_CONNECTION=sync`;
- with `INERTIA_SSR=true`, the SSR sidecar `node bootstrap/ssr/app.js` beside the web process.

Each deploy builds the frontend (`npm ci --audit false`, `npm run build:ssr`) and the binary (`cargo build --release`), then runs `starter migrate --force` and `starter oxleaf:deploy` once, before the new release serves requests. Set `CACHE_STORE=database` and keep the assets in a directory outside the release directory, named in `OXLEAF_ASSETS_LOCAL_ROOT`.

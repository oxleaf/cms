# Deploying to Laravel Cloud

Laravel Cloud runs Laravel Rust apps as they are: this site needs no Cloud-specific code, only the settings below. Create an application from this repository, then set up its environment as follows.

`starter` is the name of the app binary. If you renamed the package, use your binary's name in the commands.

## Build

Keep Cloud's build commands for Laravel Rust:

```
npm ci --audit false
npm run build
cargo build --release
```

Switch on **Use Inertia SSR**. Cloud then builds with `npm run build:ssr` instead of `npm run build`, runs the SSR sidecar next to the app and sets `INERTIA_SSR=true`.

If the first deploy shows that the toggle does not run the sidecar for this app (check 1 at the end fails), add a background process to the App cluster that runs `node bootstrap/ssr/app.js`, and set `INERTIA_SSR=true` yourself.

## Deploy commands

In this order:

```
starter migrate --force
starter oxleaf:deploy
starter queue:restart
starter schedule:interrupt
```

`migrate --force` runs the database migrations of the app and of Oxleaf. `oxleaf:deploy` runs pending content migrations, rebuilds what a schema change made stale and plans new image derivatives. `queue:restart` and `schedule:interrupt` make the queue worker and the scheduler pick up the new build. Cloud runs deploy commands once per deploy, however many instances you have.

## Database

Attach a Serverless Postgres database and use its direct connection, not the host whose name ends in `-pooler`. If you do use the `-pooler` host, add `?statement_cache_capacity=0` to its `DATABASE_URL`.

Then set three things on the database, save, and redeploy:

- **Scale to zero**: on, sleeping after 60 seconds without queries, the shortest Cloud allows. Cloud does not document its default.
- **Size**: the smallest and the largest both 0.25 CU. Raise the largest only when the database's metrics ask for it: the Starter plan lets it grow to 1 CU, which bills four times as much while it is awake.
- **Point-in-time recovery**: a retention of 1 day of point-in-time history. Cloud bills the history it keeps and does not publish the rate.

The app closes a database connection after 30 seconds without use (`src/config/database.rs`), so the database sleeps about a minute and a half after the last request.

## Object storage

Create a **public** bucket and attach it under the disk name `oxleaf-assets`. Oxleaf then keeps images and files in the bucket instead of on the local disk.

Browsers never upload to the bucket: every upload passes through the app's upload endpoint, so the bucket needs no CORS rule.

## Environment variables

- `OXLEAF_SITE_EN_URL` and `OXLEAF_SITE_NL_URL`: the environment's URL, or each site's own domain (see Custom domains).
- `OXLEAF_ADMIN_URL`: in production, the admin's own domain, such as `https://cms.example.com`. On a domain it shares with a site, the scripts of that site's pages (an analytics tag or a chat widget in a template) run with the admin's origin, in the live preview and whenever a signed-in editor visits the site, and can act in the admin as that editor. Without it the admin is at `APP_URL`.
- `CACHE_STORE=database`, so every instance shares the rate limits, the scheduler's locks and the queue restart signal.
- `SESSION_DRIVER=cookie`, as in `.env.example`: a page view then writes no session row. The site has no signed-in visitors and the admin keeps its own sessions. Switch to `database` or `redis` once the app signs in users of its own.
- `QUEUE_CONNECTION=cloud` (see Queue).

Cloud sets `APP_KEY`, `APP_URL`, `APP_ENV`, `DATABASE_URL` and `PORT` itself. Trusted proxies need no setting: the framework trusts Cloud's proxy by itself.

## Scheduler

Switch the scheduler on for the App cluster; it runs `schedule:work`. Oxleaf's tasks (the trash purge, housekeeping, and scheduled publishing on a site nobody visits) are due at minutes 0 to 2 of every hour, so a sleeping environment wakes for them once an hour. A scheduled publish does not wait for them: it goes live on the first request after its time.

A task of the app's own that runs more often than the sleep timeout keeps the environment awake.

A listener of your app on the events of a scheduled change, such as `LeafPublished`, that is not queued runs inside the request that publishes the change, before that request is answered, and the other requests wait for it up to 5 seconds. Make a listener that does slow work, such as a webhook or a cache purge, a queued listener with `#[listener(queued)]`.

## Queue

Attach a managed queue of a Flex size, and set `QUEUE_CONNECTION=cloud` in the environment's variables unless Cloud has added it: with another value the jobs go to a queue nobody works. Cloud runs the queue's workers on compute of their own, billed only while a job runs; this needs the `laravel-rust` feature `sqs`, which `Cargo.toml` already has.

Run no `queue:work` on the App cluster: an idle worker polls the jobs table every 3 seconds, which keeps the database awake for as long as the environment is, and queued jobs do not wake a sleeping environment.

A job on a Flex queue may run 90 seconds. The job that generates image derivatives marks each one ready as it writes it and is tried 3 times, and a derivative that is still missing is generated when it is first requested.

Without a managed queue, set `QUEUE_CONNECTION=sync`: the derivatives are then generated during the upload request.

## Compute and scale to zero

Run the App cluster on Flex 512 MiB. Open the App cluster, switch **Scale to zero** on when it is not, set the sleep timeout to 5 minutes, save, and redeploy: Cloud's pages disagree on whether the toggle is on for a new environment, and none documents the default sleep timeout. Keep the sleep timeout at 4 minutes or more, because a wake for the scheduled tasks lasts one sleep timeout and `schedule:work` runs them at the next two minute boundaries, and under 60 minutes, or the hourly wakes keep the environment awake.

Move to Flex 1 GiB when the environment's memory metric comes close to its limit during image uploads.

What keeps a public site awake: every request that reaches the app, a crawler's or a link preview's included, keeps the environment awake for the sleep timeout and the database for about two minutes, so the site sleeps only in gaps longer than that. Cloud's edge answers files with a cached extension itself and blocks common probe paths; it does not cache pages, which send cookies. An uptime monitor that requests a URL of the site more often than the sleep timeout keeps the environment awake around the clock.

## Health check

`/up`

## The first administrator

In the Commands tab, run once:

```
starter oxleaf:user --email <email> --name "<name>" --invite
```

Then open the link it prints and set the password.

## Custom domains

Add each site's domain, and the admin's own domain, in Cloud, and set that site's variable (`OXLEAF_SITE_EN_URL`, `OXLEAF_SITE_NL_URL`), or `OXLEAF_ADMIN_URL`, to it. No code change and no new frontend build are needed.

## Limits to know

- SQLite is not supported in production on Cloud.
- The build commands together have 15 minutes.
- The filesystem is ephemeral: what the app writes to it is gone after a deploy or a restart. That is why assets live in the bucket.
- A bucket cannot store `.html` files.

## Check after the first deploy

1. View the source of a page: the `h1` is in the HTML (SSR works).
2. Upload an image in the admin: the upload succeeds, the image's URL is on the bucket, its derivatives appear (the managed queue runs), and the environment's memory metric stays under its size.
3. Schedule a publish one minute ahead and open its page after that minute: it is live.
4. Request the site on a host name that is not one of its domains: it is refused.
5. Let the environment sleep, then wake it: the first request succeeds.
6. Upload a file of 50 MiB, Oxleaf's default upload limit: Cloud admits it.
7. Leave the site without requests for three hours, then read the metrics the same day (the Starter plan keeps them one day): the environment and the database were asleep between short wakes at the start of each hour, and the logs show the `oxleaf:` tasks at each wake.

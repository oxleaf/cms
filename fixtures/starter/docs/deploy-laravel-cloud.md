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

## Object storage

Create a **public** bucket and attach it under the disk name `oxleaf-assets`. Oxleaf then keeps images and files in the bucket instead of on the local disk.

Browsers never upload to the bucket: every upload passes through the app's upload endpoint, so the bucket needs no CORS rule.

## Environment variables

- `OXLEAF_SITE_EN_URL` and `OXLEAF_SITE_NL_URL`: the environment's URL, or each site's own domain (see Custom domains).
- `OXLEAF_ADMIN_URL`: only when the admin has a domain of its own.
- `CACHE_STORE=database`, so every instance shares the rate limits, the scheduler's locks and the queue restart signal.
- `QUEUE_CONNECTION=database` (see Queue).

Cloud sets `APP_KEY`, `APP_URL`, `APP_ENV`, `DATABASE_URL` and `PORT` itself. Trusted proxies need no setting: the framework trusts Cloud's proxy by itself.

## Scheduler

Switch the scheduler on for the App cluster; it runs `schedule:work`. Scheduled publishing, the trash purge and Oxleaf's housekeeping run through it.

## Queue

Set `QUEUE_CONNECTION=database` and add a queue worker (`queue:work`) to the App cluster; it generates the image derivatives.

Queued jobs do not wake a sleeping environment. Either keep the worker's cluster awake, or set `QUEUE_CONNECTION=sync`: the derivatives are then generated during the upload request and no worker is needed.

## Health check

`/up`

## The first administrator

In the Commands tab, run once:

```
starter oxleaf:user --email <email> --name "<name>" --invite
```

Then open the link it prints and set the password.

## Custom domains

Add each site's domain in Cloud and set that site's variable (`OXLEAF_SITE_EN_URL`, `OXLEAF_SITE_NL_URL`) to it. No code change and no new frontend build are needed.

## Limits to know

- SQLite is not supported in production on Cloud.
- The build commands together have 15 minutes.
- The filesystem is ephemeral: what the app writes to it is gone after a deploy or a restart. That is why assets live in the bucket.
- A bucket cannot store `.html` files.

## Check after the first deploy

1. View the source of a page: the `h1` is in the HTML (SSR works).
2. Upload an image in the admin: the upload succeeds, the image's URL is on the bucket, and its derivatives appear (the worker runs).
3. Schedule a publish one minute ahead: it goes live (the scheduler runs).
4. Request the site on a host name that is not one of its domains: it is refused.
5. Let the environment sleep, then wake it: the first request succeeds.
6. Upload a file of 50 MiB, Oxleaf's default upload limit: Cloud admits it.

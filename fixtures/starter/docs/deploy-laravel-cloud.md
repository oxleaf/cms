# Deploying to Laravel Cloud

Laravel Cloud runs Laravel Rust apps as they are: this site needs no Cloud-specific code, only the settings below. Create an application from this repository, then set up its environment as follows.

`starter` is the name of the app binary. If you renamed the package, use your binary's name in the commands.

## Sessions on public pages

Oxleaf serves site pages without a session. In `HandleInertiaRequests::share` and other web middleware, read it with `request.session().ok()`. Requiring a session breaks these pages. Flash messages and validation errors from the session are unavailable here. Keep shared props, props extensions and templates independent of visitor cookies and headers so that a cached response never contains another visitor's data.

Your own web routes still use sessions and CSRF protection. For forms that post to those routes over HTTPS, modern browsers send `Sec-Fetch-Site: same-origin`. For clients without that header, fetch a CSRF token from an uncached web route of your application before submitting.

If the default branch uses a different framework, check which serving mode Cloud selected. Create a process environment from the Laravel Rust branch if automatic detection picked a static site.

## Build

Keep Cloud's build commands for Laravel Rust:

```
npm ci --audit false
npm run build
cargo build --release
```

Switch on **Use Inertia SSR**. Cloud then builds with `npm run build:ssr` instead of `npm run build`, runs the SSR sidecar next to the app and sets `INERTIA_SSR=true`.

If check 1 fails, inspect the build log and the sidecar before adding a background process. Running two copies can cause a port conflict.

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

- **Scale to zero**. Choose a delay explicitly. Start with 60 seconds for the lowest idle cost. Choose 300 seconds to keep the database warm between visits during the app's five-minute idle window.
- **Size**: the smallest and the largest both 0.25 CU. Raise the largest only when the database's metrics ask for it: the Starter plan lets it grow to 1 CU, which bills four times as much while it is awake.
- **Point-in-time recovery**: a retention of 1 day of point-in-time history. Cloud bills the history it keeps and does not publish the rate.

The app closes idle connections after 30 seconds (`src/config/database.rs`). With a 60-second delay the database may sleep while the app is still warm. The next visitor pays for the database startup.

## Object storage

Create a **public** bucket and attach it under the disk name `oxleaf-assets`. Oxleaf then keeps images and files in the bucket instead of on the local disk.

Browsers never upload to the bucket: every upload passes through the app's upload endpoint, so the bucket needs no CORS rule.

## Environment variables

- `OXLEAF_SITE_EN_URL` and `OXLEAF_SITE_NL_URL`: the environment's URL, or each site's own domain (see Custom domains).
- `OXLEAF_ADMIN_URL`: in production, the admin's own domain, such as `https://cms.example.com`. On a domain it shares with a site, the scripts of that site's pages (an analytics tag or a chat widget in a template) run with the admin's origin, in the live preview and whenever a signed-in editor visits the site, and can act in the admin as that editor. Without it the admin is at `APP_URL`.
- `CACHE_STORE=database`, so every instance shares the rate limits, the scheduler's locks and the queue restart signal.
- `SESSION_DRIVER=cookie` for the app's own web routes, as in `.env.example`. Public Oxleaf pages start no session and the admin manages its own sessions.
- `QUEUE_CONNECTION=cloud` (see Queue).

Cloud sets `APP_KEY`, `APP_URL`, `APP_ENV`, `DATABASE_URL` and `PORT` itself. Trusted proxies need no setting: the framework trusts Cloud's proxy by itself.

## Scheduler

Switch on the App cluster's scheduler (`schedule:work`). Tasks are due at minutes 0 to 2 each hour. A sleeping Laravel Rust environment can miss the entire window. The first request that reads content checks for scheduled changes before serving it. It also picks up overdue trash purges, authentication cleanup and upload sweeps. Use the same shared cache on every replica. On a dormant site, events and audit records can arrive late. Keep the environment awake if an integration must run exactly on schedule.

A task of the app's own that runs more often than the sleep timeout keeps the environment awake.

Queue slow listeners such as webhooks on `LeafPublished` with `#[listener(queued)]`. An inline listener holds up the request that publishes the change. Other requests that still see due work share one wait of up to 5 seconds from the start of that job. They then check the database again. A public page returns 503 while an expired version might still be live.

## Queue

Attach a managed queue of a Flex size and explicitly set `QUEUE_CONNECTION=cloud`. Check this variable after attachment. Keep the worker's `tries` option unset. Laravel Rust jobs set their own retry count. Cloud runs the queue workers on separate compute. The starter already enables the `sqs` feature.

Run no `queue:work` on the App cluster: an idle worker polls the jobs table every 3 seconds, which keeps the database awake for as long as the environment is, and queued jobs do not wake a sleeping environment.

A job on a Flex queue may run 90 seconds. The job that generates image derivatives marks each one ready as it writes it and is tried 3 times, and a derivative that is still missing is generated when it is first requested.

Without a managed queue, set `QUEUE_CONNECTION=sync`: the derivatives are then generated during the upload request.

## Compute and scale to zero

Start with Flex 512 MiB. Verify **Scale to zero**, set the sleep timeout to 5 minutes, save and redeploy. An environment can sleep through the scheduled tasks. No manual wake interval is required.

Move to Flex 1 GiB when the environment's memory metric comes close to its limit during image uploads.

Each request that reaches the app restarts its sleep timeout. This includes crawlers, link previews and external uptime monitors. Public pages use `Cache-Control: private, no-cache` to keep HTML and Inertia responses out of shared caches. Keep a staging site behind authentication if it is private. Search engine exclusions only affect indexing.

## Health check

`/up`

## The first administrator

In the Commands tab, run once:

```
starter oxleaf:user --email <email> --name "<name>" --invite
```

Open the printed link and set the password. Before inviting others, finish the admin domain setup and configure a real mailer. For example, connect Resend, verify the sender domain and set `MAIL_MAILER=resend`, `RESEND_API_KEY`, `MAIL_FROM_ADDRESS` and `MAIL_FROM_NAME`. With the default `log` mailer the message only reaches the application log. Limit access to the log because an invitation contains a sign-in link.

## Custom domains

Add each site's domain, and the admin's own domain, in Cloud, and set that site's variable (`OXLEAF_SITE_EN_URL`, `OXLEAF_SITE_NL_URL`), or `OXLEAF_ADMIN_URL`, to it. No code change and no new frontend build are needed.

## Limits to know

- SQLite is not supported in production on Cloud.
- The build commands together have 15 minutes.
- The filesystem is ephemeral: what the app writes to it is gone after a deploy or a restart. That is why assets live in the bucket.
- A bucket cannot store `.html` files.

- If an MCP client receives a firewall response before reaching the app, check the edge logs and verify that the client identifies itself with an appropriate User-Agent.
- The edge may inject a browser detection script. Check CSP reports against the delivered HTML. Keep a strict script policy and ask the platform about script injection if it conflicts.

## Check after the first deploy

1. View the source of a page: the `h1` is in the HTML (SSR works).
2. Upload an image in the admin: the upload succeeds, the image's URL is on the bucket, its derivatives appear (the managed queue runs), and the environment's memory metric stays under its size.
3. Schedule a publish one minute ahead and open its page after that minute: it is live.
4. Request the site on a host name that is not one of its domains: it is refused.
5. Let the environment sleep, then wake it: the first request succeeds.
6. Try an upload near your configured size limit. Verify the app, proxy and storage all accept it. A 45.8 MiB image worked on Flex 512 MiB in a test deployment.
7. Leave the site idle over an hour boundary. Check the sleep metrics, then open a page and verify that scheduled changes and overdue cleanup took effect. The scheduler may have missed all three minutes during sleep.

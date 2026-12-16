# Deploying to a server of your own

A server runs the site as a few system services behind a reverse proxy. This guide uses Linux with systemd; any process manager that restarts a process when it stops works the same way.

`starter` is the name of the app binary. If you renamed the package, use your binary's name.

## Sessions on public pages

Oxleaf serves site pages without a session. In `HandleInertiaRequests::share` and other web middleware, read it with `request.session().ok()`. Requiring a session breaks these pages. Flash messages and validation errors from the session are unavailable here. Keep shared props, props extensions and templates independent of visitor cookies and headers so that a cached response never contains another visitor's data.

Your own web routes still use sessions and CSRF protection. For forms that post to those routes over HTTPS, modern browsers send `Sec-Fetch-Site: same-origin`. For clients without that header, fetch a CSRF token from an uncached web route of your application before submitting.

## What the host must provide

1. A way to run the app binary with environment variables, reachable on its port: a systemd service, listening on `127.0.0.1:8000` by default (`SERVER_HOST`, `SERVER_PORT`).
2. Postgres 16 or newer, or SQLite on a persistent disk with `DATABASE_URL=sqlite://<path>?mode=rwc&synchronous=full`. SQLite runs in WAL mode with `synchronous` `NORMAL`, under which a power loss can roll back the last commits; the `-wal` and `-shm` files next to the database belong to it and to its backup.
3. A public storage disk named `oxleaf-assets`: a directory outside the release directory that survives deploys, named in `OXLEAF_ASSETS_LOCAL_ROOT`, or an S3-compatible bucket (below). Several servers need the bucket, or a directory they all share.
4. The deploy commands, run once per deploy from one instance: the deploy script below.
5. The scheduler: `starter schedule:work` as a service, or the cron line `* * * * * cd /srv/site/current && ./starter schedule:run`. Oxleaf's tasks are due at minutes 0 to 2 of every hour; scheduled content goes live on the first request after its time without waiting for them (see Scheduled changes on the minute).
6. A queue worker (`starter queue:work`) for the image derivatives, or `QUEUE_CONNECTION=sync`.
7. Node next to each web instance, only for Inertia SSR: `node bootstrap/ssr/app.js`.
8. Requests for every site domain and the admin domain routed to the app with their original `Host` header, by a reverse proxy that terminates TLS, that the app trusts, and whose body limit admits an upload of 50 MiB (below).
9. A mail transport for invitations and password resets: the `MAIL_` settings.
10. A cache store that every process of the site shares, for rate limits, scheduler locks and the queue restart signal: `CACHE_STORE=database` or `redis`.

## Layout

```
/srv/site/
├── source/            a checkout of this repository, where the build runs
├── releases/<time>/   one directory per deploy
├── current            a link to the release that serves
└── shared/
    ├── .env
    └── oxleaf-assets/
```

`shared/.env` holds the production environment. Next to the variables of `.env.example`:

```
APP_ENV=production
APP_DEBUG=false
APP_URL=https://example.com
OXLEAF_SITE_EN_URL=https://example.com
OXLEAF_SITE_NL_URL=https://example.nl
DB_CONNECTION=postgres
DATABASE_URL=postgres://site:secret@127.0.0.1/site
CACHE_STORE=database
QUEUE_CONNECTION=database
INERTIA_SSR=true
OXLEAF_ASSETS_LOCAL_ROOT=/srv/site/shared/oxleaf-assets
```

Generate `APP_KEY` once with `./starter key:generate --show`.

## Services

One unit per process, each run as the user `site` from the current release. `/etc/systemd/system/site-web.service`:

```ini
[Unit]
Description=Site: web
After=network.target

[Service]
User=site
WorkingDirectory=/srv/site/current
ExecStart=/srv/site/current/starter
Restart=always

[Install]
WantedBy=multi-user.target
```

The other units differ only in `Description` and `ExecStart`:

| Unit | `ExecStart` |
|---|---|
| `site-worker.service` | `/srv/site/current/starter queue:work` |
| `site-scheduler.service` | `/srv/site/current/starter schedule:work` |
| `site-ssr.service`, with `INERTIA_SSR=true` | `/usr/bin/node bootstrap/ssr/app.js` |

## The deploy script

```sh
#!/bin/sh
set -eu
cd /srv/site/source
git pull
npm ci --audit false
npm run build:ssr
cargo build --release
npm prune --omit=dev

release=/srv/site/releases/$(date +%Y%m%d%H%M%S)
mkdir -p "$release/resources" "$release/storage"
cp target/release/starter "$release/"
cp -R public bootstrap node_modules "$release/"
cp -R resources/views "$release/resources/"
ln -s /srv/site/shared/.env "$release/.env"

cd "$release"
./starter migrate --force
./starter oxleaf:deploy
ln -sfn "$release" /srv/site/current
sudo systemctl restart site-web site-ssr site-scheduler
./starter queue:restart
./starter schedule:interrupt
```

The deploy commands run once, from one server, before the new release serves requests. The web process, the SSR sidecar and `schedule:work` restart from the new release. `queue:restart` makes the worker finish its current job and exit, and systemd starts it again from the new release; `schedule:interrupt` stops a `schedule:run` that is still repeating tasks with the previous build. The database and content migrations only go forward: rolling back the code does not roll back the database.

## Scheduled changes on the minute

Oxleaf's tasks (the trash purge, housekeeping, and scheduled publishing on a site nobody visits) are due at minutes 0 to 2 of every hour. Scheduled content does not wait for them: it goes live on the first request after its time. On a site that gets no request, the audit entry and the events of a scheduled change (and a webhook or a cache purge an app hangs on them) can come up to an hour later; each carries the time the schedule named.

A host that never sleeps can run the job every minute at no cost. Add one task to the app's own schedule, in `src/console/mod.rs` (declared with `pub mod console;` in `src/lib.rs`):

```rust
use laravel::container::Inject;
use laravel::schedule::{self, Schedule};
use oxleaf::editorial::SchedulerRunner;

#[schedule::tasks]
fn schedule(schedule: &mut Schedule) {
    schedule
        .call(|runner: Inject<SchedulerRunner>| async move {
            runner.run_job("schedule.run_due").await;
        })
        .name("app:schedule.run_due")
        .every_minute()
        .on_one_runner();
}
```

Each due item still runs once, whichever task or request gets to it first.

Queue slow listeners such as webhooks on `LeafPublished` with `#[listener(queued)]`. An inline listener holds up the request that publishes the change. Other requests that still see due work share one wait of up to 5 seconds from the start of that job. They then check the database again. A public page returns 503 while an expired version might still be live.

## The admin on its own domain

In production, give the admin a domain of its own, such as `https://cms.example.com`, in `OXLEAF_ADMIN_URL`, and route it to the app like the site domains. On a domain it shares with a site, the scripts of that site's pages (an analytics tag or a chat widget in a template) run with the admin's origin, in the live preview and whenever a signed-in editor visits the site, and can act in the admin as that editor. Without the variable the admin is at `APP_URL`.

## The reverse proxy

The proxy terminates TLS for every site domain and the admin domain and passes requests to `127.0.0.1:8000`. It must pass the original `Host` header, and it must admit request bodies of 50 MiB (Oxleaf's default upload limit), because every upload is a `PUT` through the app.

Trust the proxy in `src/app.rs`, in the `with_middleware` closure. Otherwise every request looks like plain `http` from the proxy's address: asset and upload URLs start with `http://`, and the sign-in limit counts the proxy instead of each visitor:

```rust
.with_middleware(|middleware, _| {
    middleware.trust_proxies(["127.0.0.1"]);
    // …
})
```

Keep `SERVER_IDLE_TIMEOUT` (75 seconds by default) above the proxy's upstream idle timeout, so the proxy never reuses a connection the app is closing. Never set it to `0`: that also removes the limit on how long a request's headers may take.

## A bucket instead of the directory

To keep assets in an S3-compatible bucket, add the `laravel-rust` feature `"s3"` to the `features` of `laravel-rust` in `Cargo.toml`, and add the disk `oxleaf-assets` in `src/config/filesystems.rs`:

```rust
use laravel::config::filesystems::{Filesystems, S3Disk};
use laravel::config::{self, Env};

#[config::section]
fn filesystems(env: &Env) -> Filesystems {
    let mut filesystems = Filesystems::from_env(env);
    filesystems.add_disk("oxleaf-assets", S3Disk::from_env(env));
    filesystems
}
```

Declare the file with `mod filesystems;` in `src/config/mod.rs`, next to `mod database;`. `S3Disk::from_env` reads `AWS_BUCKET`, `AWS_DEFAULT_REGION`, `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY`, `AWS_ENDPOINT` (for a provider other than AWS) and `AWS_URL` (the bucket's public URL). The bucket must be publicly readable. Then remove `OXLEAF_ASSETS_LOCAL_ROOT`.

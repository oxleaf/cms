# Deploying with Docker

The `Dockerfile` builds one image with the app binary, the built frontend and Node for the SSR sidecar. `docker/entrypoint.sh` runs one process per container, picked by its first argument:

| Argument | Runs |
|---|---|
| `web` | The SSR sidecar `node bootstrap/ssr/app.js` when `INERTIA_SSR=true`, then the app binary |
| `worker` | `starter queue:work` |
| `scheduler` | `starter schedule:work` |
| `deploy` | `starter migrate --force`, `starter oxleaf:deploy`, `starter queue:restart`, `starter schedule:interrupt` |
| anything else | That command of the app binary, such as `oxleaf:user` |

`starter` is the name of the app binary. If you renamed the package, change it in the `Dockerfile` and in `docker/entrypoint.sh`.

## Sessions on public pages

Oxleaf serves site pages without a session. In `HandleInertiaRequests::share` and other web middleware, read it with `request.session().ok()`. Requiring a session breaks these pages. Flash messages and validation errors from the session are unavailable here. Keep shared props, props extensions and templates independent of visitor cookies and headers so that a cached response never contains another visitor's data.

Your own web routes still use sessions and CSRF protection. For forms that post to those routes over HTTPS, modern browsers send `Sec-Fetch-Site: same-origin`. For clients without that header, fetch a CSRF token from an uncached web route of your application before submitting.

## Running the site with Compose

`compose.yaml` runs the site on one Docker host: Postgres, the deploy commands once, then the `web`, `worker` and `scheduler` services. Every service that runs the app takes its environment from `.env`:

```
cp .env.example .env
docker compose build
docker compose run --rm --no-deps web key:generate --show
```

In `.env`, set `APP_KEY` to the printed key, `APP_URL`, `OXLEAF_SITE_EN_URL` and `OXLEAF_SITE_NL_URL` to the site's domains, `INERTIA_SSR=true` (the image has the SSR build), and the `MAIL_` settings. Compose itself sets `APP_ENV=production`, the Postgres `DATABASE_URL`, `CACHE_STORE=database` and `OXLEAF_ASSETS_LOCAL_ROOT`. Then start the site and create the first administrator:

```
docker compose up -d
docker compose run --rm web oxleaf:user --email <email> --name "<name>" --invite
```

The site answers on `127.0.0.1:8000`, for a proxy on the same machine (below). To deploy a new version, update the code and run `docker compose up -d --build`: the `deploy` service runs the deploy commands once, and the other services start after it.

Assets live on the named volume mounted at `/app/storage/app/oxleaf-assets` in every service that runs the app, and the database on the volume of `postgres`. Back up both.

## What the host must provide

1. A way to run the app binary with environment variables, reachable on its port: the containers, which listen on `0.0.0.0:8000` (`SERVER_HOST`, `SERVER_PORT`).
2. Postgres 16 or newer (the `postgres` service), or SQLite on a persistent volume with `DATABASE_URL=sqlite://<path>?mode=rwc&synchronous=full`. SQLite runs in WAL mode with `synchronous` `NORMAL`, under which a power loss can roll back the last commits; the `-wal` and `-shm` files next to the database belong to it and to its backup.
3. A public storage disk named `oxleaf-assets`: the volume, which the containers of one Docker host share, or an S3-compatible bucket (below). A deploy across several hosts needs the bucket.
4. The deploy commands, run once per deploy from one instance: the `deploy` service.
5. The scheduler: the `scheduler` service (`schedule:work`). Oxleaf's tasks are due at minutes 0 to 2 of every hour; scheduled content goes live on the first request after its time without waiting for them (see Scheduled changes on the minute).
6. A queue worker (`queue:work`) for the image derivatives, or `QUEUE_CONNECTION=sync`: the `worker` service.
7. Node next to each web instance, only for Inertia SSR: in the image.
8. Requests for every site domain and the admin domain routed to the app with their original `Host` header, through a proxy that terminates TLS, that the app trusts, and whose body limit admits an upload of 50 MiB (below).
9. A mail transport for invitations and password resets: the `MAIL_` settings in `.env`.
10. A cache store that every process of the site shares, for rate limits, scheduler locks and the queue restart signal: `CACHE_STORE=database`, set by Compose, or `redis`.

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

## A proxy in front

A reverse proxy on the host terminates TLS for every site domain and the admin domain and passes requests to `127.0.0.1:8000`. It must pass the original `Host` header, and it must admit request bodies of 50 MiB (Oxleaf's default upload limit), because every upload is a `PUT` through the app.

Trust the proxy in `src/app.rs`, in the `with_middleware` closure. Otherwise every request looks like plain `http` from the proxy's address: asset and upload URLs start with `http://`, and the sign-in limit counts the proxy instead of each visitor. Requests reach the container from Docker's network, so list that network, or `"*"` when nothing but the proxy can reach port 8000:

```rust
.with_middleware(|middleware, _| {
    middleware.trust_proxies(["172.16.0.0/12"]);
    // …
})
```

Keep `SERVER_IDLE_TIMEOUT` (75 seconds by default) above the proxy's upstream idle timeout, so the proxy never reuses a connection the app is closing. Never set it to `0`: that also removes the limit on how long a request's headers may take.

## A bucket instead of the volume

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

Declare the file with `mod filesystems;` in `src/config/mod.rs`, next to `mod database;`. `S3Disk::from_env` reads `AWS_BUCKET`, `AWS_DEFAULT_REGION`, `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY`, `AWS_ENDPOINT` (for a provider other than AWS) and `AWS_URL` (the bucket's public URL); set them in `.env`. The bucket must be publicly readable. Then remove `OXLEAF_ASSETS_LOCAL_ROOT` and the `assets` volume from `compose.yaml`.

# Deploying to Laravel Cloud

Laravel Cloud deploys Laravel Rust apps as they are; this site needs no Cloud-specific code.

1. Create an application from this repository. Cloud builds with `npm ci --audit false`, `npm run build` and `cargo build --release`; switch on "Use Inertia SSR" to build with `npm run build:ssr` and run the SSR sidecar.
2. Attach a Serverless Postgres database and a public bucket under the disk name `oxleaf-assets`.
3. Set `OXLEAF_SITE_EN_URL` and `OXLEAF_SITE_NL_URL` to the environment's URL or to the sites' domains, and `CACHE_STORE=database`.
4. Deploy commands, in this order: `starter migrate --force`, `starter oxleaf:deploy`, `starter queue:restart`, `starter schedule:interrupt`.
5. Switch the scheduler on and add a queue worker, with `QUEUE_CONNECTION=database`.
6. Create the first administrator in the Commands tab: `starter oxleaf:user --email <email> --name "<name>" --invite`.

# Deploying with Docker

`Dockerfile` builds one image with the app binary, the built frontend and Node for the SSR sidecar. `docker/entrypoint.sh` runs one process per container: `web`, `worker`, `scheduler` or `deploy`.

`compose.yaml` runs the site on one Docker host:

```
cp .env.example .env    # set APP_KEY and the site URLs
docker compose up -d
```

The `deploy` service runs `migrate --force` and Oxleaf's deploy steps once, then `web`, `worker` (`queue:work`) and `scheduler` (`schedule:work`) start. Assets live on the volume mounted at `/app/storage/app/oxleaf-assets` in every service; a deploy across several hosts needs a bucket named `oxleaf-assets` instead.

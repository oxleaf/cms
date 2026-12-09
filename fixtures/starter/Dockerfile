# The site as one image: the app binary, the built frontend and Node for the SSR sidecar.
# docker/entrypoint.sh picks the process by its first argument: web, worker, scheduler or deploy.

FROM node:26-bookworm-slim AS frontend
WORKDIR /app
COPY package.json package-lock.json ./
RUN npm ci --audit false
COPY . .
RUN npm run build:ssr && npm prune --omit=dev

FROM rust:1-slim-bookworm AS app
WORKDIR /app
COPY rust-toolchain.toml ./
RUN rustup show active-toolchain || rustup toolchain install
COPY . .
RUN cargo build --release

FROM debian:bookworm-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --create-home --uid 10001 site
WORKDIR /app
COPY --from=frontend /usr/local/bin/node /usr/local/bin/node
COPY --from=frontend /app/node_modules ./node_modules
COPY --from=frontend /app/public ./public
COPY --from=frontend /app/bootstrap/ssr ./bootstrap/ssr
COPY --from=app /app/target/release/starter ./starter
COPY resources/views ./resources/views
COPY docker/entrypoint.sh ./entrypoint.sh
RUN mkdir -p storage/app/oxleaf-assets storage/logs && chown -R site:site storage
ENV APP_ENV=production SERVER_HOST=0.0.0.0
EXPOSE 8000
USER site
ENTRYPOINT ["./entrypoint.sh"]
CMD ["web"]

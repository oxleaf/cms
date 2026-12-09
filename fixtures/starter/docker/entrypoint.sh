#!/bin/sh
# Runs one process of the site: web, worker, scheduler or deploy. Any other arguments run as a
# command of the app binary.
set -eu

role="${1:-web}"

case "$role" in
  web)
    if [ "${INERTIA_SSR:-false}" = "true" ]; then
      node bootstrap/ssr/app.js &
    fi
    exec ./starter
    ;;
  worker)
    exec ./starter queue:work
    ;;
  scheduler)
    exec ./starter schedule:work
    ;;
  deploy)
    ./starter migrate --force
    ./starter oxleaf:deploy
    ./starter queue:restart
    exec ./starter schedule:interrupt
    ;;
  *)
    exec ./starter "$@"
    ;;
esac

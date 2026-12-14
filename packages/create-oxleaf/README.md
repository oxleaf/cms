# create-oxleaf

Create a Laravel Rust site with Oxleaf, its admin and MCP server. Choose Vue or React. Both use the same content model, demo content and deployment guides.

```sh
npm create oxleaf@latest my-site
```

Install [Rust and Cargo](https://rustup.rs/), Node.js 22.12 or newer, npm and tar first. The installer uses a new directory, checks the starter archive against the checksums shipped with its own version, sets up the app, builds the frontend and starts the server. Visit [the site](http://localhost:8000/) or [the admin](http://localhost:8000/admin). The MCP endpoint is `/mcp`.

Use the arrow keys to choose and Enter to accept. On a narrow terminal, type the value shown in parentheses or press Enter for the default. Ctrl+C cancels the questions before setup creates a directory. Set `NO_COLOR=1` for plain output.

## Unattended setup

```sh
npm create oxleaf@latest my-site -- --frontend react --db sqlite --no-demo --yes --json
```

The JSON summary includes the path to a private invitation file under `storage/app`. Open the link in that file and delete the file after accepting. To create demo content later, run `cargo run -- db:seed` in the project.

To seed immediately, supply a password through standard input. The first administrator must be active before seeding.

```sh
printf '%s\n' "$ADMIN_PASSWORD" | npm create oxleaf@latest news -- \
  --frontend vue --languages nl --email me@example.test --name "Jo" \
  --password-stdin --yes --json
```

The default languages are `en,nl`. A single language (`en` or `nl`) serves its home page at `/`. For `--db postgres`, set `OXLEAF_DATABASE_URL` to an empty database dedicated to the new site. The installer runs migrations on that database.

Use `--no-start` to skip starting the server. Unattended setup also skips it. Start the resulting app with `cargo run` from its directory. For frontend development run `npm run dev` in another terminal. If setup stops, the new directory remains available and its README explains the commands.

## Local release checks

A release of `create-oxleaf` includes `starters.json`, with SHA-256 checksums for `starter-vue.tar.gz` and `starter-react.tar.gz` from the same version of `oxleaf/starter`. To test before publishing, set `OXLEAF_STARTER_DIR` to the directory of those archives. Checksums are verified in both modes.

Run `npm install` and `npm test` to check the installer.

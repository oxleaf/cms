# Contributing to Oxleaf

Thank you for your interest in Oxleaf.

**Bug fixes and performance improvements are welcome. A pull request for a new feature without
prior agreement is closed.**

Oxleaf is designed by its maintainers around a clear [vision](VISION.md), and new features are
planned on the [roadmap](ROADMAP.md). We keep the scope small on purpose: every feature is code
someone maintains for years. Many ideas fit better as an extension crate, which can live outside
the core.

## Security problems

Never report a security problem in a public issue or pull request. Read [SECURITY.md](SECURITY.md)
and [open a private report](https://github.com/oxleaf/cms/security/advisories/new).

## Report a bug or a performance problem

[Open an issue](https://github.com/oxleaf/cms/issues/new/choose) with the bug or performance form.

- Search the open and closed issues first.
- Report one problem per issue.
- Give the fewest steps that show it. A small public repository or a failing test helps most.
- For performance, give numbers: before and after, how you measured, and on what machine.

Issues are not for feature requests or support questions.

## Before you open a pull request

- **A small, clear fix:** open the pull request. An issue first is not needed.
- **A larger change, or a change in behaviour:** open an issue first, and wait until a maintainer
  labels it `status/accepted`.
- **A feature:** only for an issue labelled `kind/feature` and `status/accepted`. Other feature
  pull requests are closed.
- Keep one change per pull request. A refactor goes in a pull request of its own.

## Branches and releases

- `main` is the only long-lived branch. Fork the repository, work on a short-lived branch
  (`fix/…`, `feature/…` or `chore/…`), and open your pull request against `main`.
- A pull request lands with a merge commit once CI is green and a maintainer has approved it. Only
  the maintainers merge.
- Releases are [SemVer](https://semver.org) tags on `main`: `v0.1.0-alpha.7`, then `-beta.1`, then
  `v0.1.0`. The crates and the npm packages share one version.

## Set up

The repository pins its tools:

- Rust: `rust-toolchain.toml`. [rustup](https://rustup.rs) installs the right version for you.
- Node.js: `.node-version`. pnpm: `packageManager` in `package.json`.
- cargo-nextest: `cargo install cargo-nextest --locked --version 0.9.152`.

Then install the dependencies and build the admin and the frontend packages:

```sh
pnpm install --frozen-lockfile
pnpm build
```

## Checks

These are the checks a pull request needs. Run them before you push:

```sh
cargo --locked fmt --all --check
pnpm format:check
cargo clippy --locked --workspace --all-targets \
  --features oxleaf/testing,oxleaf/inertia,oxleaf/minijinja -- -D warnings
pnpm lint
pnpm typecheck
pnpm test
```

The Rust tests run on SQLite:

```sh
mkdir -p target/harness/db
OXLEAF_TEST_DB=sqlite DB_CONNECTION=sqlite \
  DATABASE_URL="sqlite://$PWD/target/harness/db/t_site.sqlite?mode=rwc" \
  cargo nextest run --locked --workspace \
  --features oxleaf/testing,oxleaf/inertia,oxleaf/minijinja -E 'not test(ac_fixt_18_)'
```

To run them on PostgreSQL 16 or newer as well, set `OXLEAF_TEST_DB=postgres` and
`OXLEAF_TEST_PG_URL` to a server where the user may create databases, for example
`postgres://oxleaf@127.0.0.1:5432/postgres`.

Before a change lands, a maintainer also runs PostgreSQL, the end-to-end suite, the benchmarks and
a production-like build. You do not need to.

## Tests

- A bug fix adds a test that fails without the fix.
- A performance change shows its numbers in the pull request.
- Put a new test next to the closest existing test. A maintainer may move or rename it when your
  change lands.

## Commits and pull requests

The [`git-conventions`](.agents/skills/git-conventions/SKILL.md) skill holds these rules for your
agent.

- Commit subjects follow [Conventional Commits](https://www.conventionalcommits.org), with the area
  in brackets: `fix(admin): keep the form when a tab switches`, `perf(content): …`, `docs: …`.
- Write the pull request description yourself: what changes, why, and how you tested it.
- A maintainer may land your pull request from their own machine after the full checks. Your
  commits keep your name.

## Using AI tools

Oxleaf itself is built with agents, so use AI tools as much as you like. Just no slop: understand
what you submit and stand behind it. Mass-generated issues and pull requests are closed.

## Be kind

Be friendly and to the point. The maintainers may close, lock or delete anything, and block anyone,
that does not help Oxleaf.

## No support

Oxleaf is free and open source and comes as is. The maintainers give no support and make no promises
about replies or fixes. Issues are for bugs and performance only.

## License

Oxleaf is [MIT licensed](LICENSE). By contributing, you agree that your contribution is licensed
under the same terms.

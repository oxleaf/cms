# Security policy

Please do not report a security problem in a public issue, pull request or comment.

## Report a vulnerability

Use GitHub's private vulnerability reporting:
[open a private report](https://github.com/oxleaf/cms/security/advisories/new). Only the
maintainers see it.

Tell us:

- what an attacker can do, and what they need first: an account, a role, an agent token, or only
  network access;
- the Oxleaf version (tag or commit) and the database;
- the fewest steps or the smallest code that show it.

## What happens next

Oxleaf is free and open source, and it comes as is, without a warranty (see [LICENSE](LICENSE)). The
maintainers look at reports when they can. There is no promised response time and no promise of a
fix. When a fix ships, we publish an advisory and credit you unless you ask us not to.

Please do not share details before a fix is out.

## Supported versions

Oxleaf is in alpha. Security fixes go to `main` and the next pre-release.

| Version                        | Supported |
| ------------------------------ | --------- |
| The latest `0.1.0-alpha.*` tag | Yes       |
| Older tags                     | No        |
| `0.0.x` on crates.io and npm   | No        |

The `0.0.x` packages only print their version and links to the project.

## Scope

In scope: the `oxleaf` and `oxleaf-macros` crates, the admin, the `@oxleaf` npm packages and the
starter kit in this repository.

Not a vulnerability in Oxleaf:

- **What an extension does on the server.** An extension is a Rust crate you add to your app and
  compile in. It runs with your app's rights, without a sandbox. Review an extension before you add
  it, and pin it with `Cargo.lock`. Oxleaf does guarantee that no extension JavaScript runs in the
  admin; a way around that is a vulnerability.
- **A build with the cargo feature `testing`.** It turns on the test kit and the test-mode
  endpoints, and is never meant for production.
- **Problems in Laravel Rust or another dependency.** Report those to their maintainers. Tell us
  too when Oxleaf uses the dependency in a way that makes it worse.

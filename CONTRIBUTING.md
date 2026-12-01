# Contributing to Mesa Viva

## Branching rule
1. Update `main`: `git switch main && git pull`.
2. Branch off it: `git switch -c phase-N/short-topic` (for example `phase-4/waiter-alert`).
3. Commit small steps. Enable the secret hook once per clone: `git config core.hooksPath .githooks`.
4. Push and open a pull request into `main`. Write `Closes #N` for the roadmap issue it finishes.
5. Wait for CI to pass (secret scan, unit tests, browser suite) and for one review.
6. Merge with "Squash and merge", then delete the branch.

`main` is protected: no direct pushes, a pull request with passing CI is required.

## Before you open a PR
- `cargo test -p mesaviva-core`
- `BASE=http://127.0.0.1:8787 node tools/e2e/check.mjs` against `wrangler dev`
- New UI text in all three languages (PT, EN, ES) in `worker/src/i18n.rs`
- New `/admin` or `/staff` route goes through `require` and has a test
- No secrets, `.dev.vars` or `.qa.env` in the diff

See `CLAUDE.md` for the project map and rules, and `COMECE-AQUI.md` to deploy your own copy.

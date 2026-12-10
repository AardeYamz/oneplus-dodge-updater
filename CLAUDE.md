# oneplus-dodge-updater

## Bump the minor version when code changes

Every PR that changes code bumps the minor version (`0.11.0` → `0.12.0`) in the same PR.

- **Code** is `toolbox/src`, `toolbox/ui`, `toolbox/build.rs`, `toolbox/fetch-theme.js`, `toolbox/capabilities`, `toolbox/tauri.conf.json` and `scripts/`. Docs, our own CI workflow edits and theme pin bumps don't count.
- **Dependency updates count too:** every Dependabot PR (cargo or actions), and dependency bumps made by hand.
- **It is automatic.** The Version workflow (`.github/workflows/version.yml`) commits the bump to each open, ready PR that needs it, Dependabot's included, merging `main` into a stale one first; pull before pushing again. Drafts, forks and PRs labelled `no-sync` are skipped. `build (linux)` fails while the bump is missing, so nothing merges without it.
- Open PRs can show the same next version. Only one can merge with it; the others are bumped again.
- To bump by hand (a larger bump, or a skipped PR), change `version` in `toolbox/Cargo.toml` and the `dodge-toolbox` entry in `toolbox/Cargo.lock`. A version above `main`'s is left as it is.
- The same workflow tags the commit on `main` `vX.Y.Z` after the merge; don't tag by hand.

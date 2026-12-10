# oneplus-dodge-updater

## Bump the minor version when code changes

Every PR that changes code bumps the minor version (`0.11.0` → `0.12.0`) in the same PR.

- **Code** is `toolbox/src`, `toolbox/ui`, `toolbox/build.rs`, `toolbox/fetch-theme.js`, `toolbox/capabilities`, `toolbox/tauri.conf.json` and `scripts/`. Docs, CI workflows, dependency-only bumps and theme pin bumps don't count.
- Change `version` in `toolbox/Cargo.toml` and the `dodge-toolbox` entry in `toolbox/Cargo.lock`.
- After the PR merges, tag the merge commit and push the tag: `git tag -a v0.12.0 <sha> -m "v0.12.0: <title>"`, then `git push origin v0.12.0`.

# oneplus-dodge-updater

## Bump the minor version when code changes

Every PR that changes code bumps the minor version (`0.11.0` → `0.12.0`) in the same PR.

- **Code** is `toolbox/src`, `toolbox/ui`, `toolbox/build.rs`, `toolbox/fetch-theme.js`, `toolbox/capabilities`, `toolbox/tauri.conf.json` and `scripts/`. Docs, our own CI workflow edits and theme pin bumps don't count.
- **Dependency updates count too:** every Dependabot PR (cargo or actions), and dependency bumps made by hand.
- **Dependabot can't bump the version, and no workflow does it yet.** Patch and minor Dependabot PRs auto-merge on their own, so when starting a PR, check for merged ones since the last tag (`git log $(git describe --tags --abbrev=0)..origin/main`), tag each one's merge commit with the next minor version, and carry the latest number into `Cargo.toml`.
- Change `version` in `toolbox/Cargo.toml` and the `dodge-toolbox` entry in `toolbox/Cargo.lock`.
- After the PR merges, tag the merge commit and push the tag: `git tag -a v0.12.0 <sha> -m "v0.12.0: <title>"`, then `git push origin v0.12.0`.

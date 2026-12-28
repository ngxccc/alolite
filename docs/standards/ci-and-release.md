# CI, release, and automation standards

## 1. Workflow ownership

Each workflow under `.github/workflows/` owns one responsibility. A check runs in one workflow and nowhere else. Other workflows reuse it via `workflow_call` or consume its artifact.

| File                  | Owns                                                                                                                                                    |
| :-------------------- | :------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `ci.yml`              | Rust core and MCP format, clippy, and unit or integration tests; Desktop UI checks and build; Linux and Windows (`windows-check`) Tauri release checks. |
| `build.yml`           | Linux `.deb`, `.rpm`, `.AppImage`, `.tar.gz` and Windows NSIS installer package builds in `packaging/`.                                                 |
| `docker-ci.yml`       | GHCR CI container image build in `packaging/docker/**` for `desktop-check` and `build`.                                                                 |
| `security.yml`        | Trivy filesystem scan, CodeQL, and `cargo-deny` dependency policy checks for advisories, licenses, bans, and sources.                                   |
| `release.yml`         | Tag detection (`v*`), binary and package verification, and GitHub Release publishing.                                                                   |
| `labels.yml`          | PR `area:*` labels from `.github/labeler.yml`, `type:*` labels from Conventional Commit titles, and `breaking-change` on `!:`.                          |
| `pr-hygiene.yml`      | Enforces Conventional Commit PR titles and `.github/PULL_REQUEST_TEMPLATE.md` required sections (`Summary`, `Context`, `Evidence`, `Checklist`).        |
| `assign.yml`          | Self-service `/assign` and `/unassign` issue comments (plus maintainer `@user` targeting) and 14-day stale-claim unassign.                              |
| `triage-commands.yml` | Maintainer-only issue slash commands (`/epic`, `/needs-split`, `/priority`, `/wontfix`, `/duplicate`).                                                  |

- Do not duplicate quality commands across workflows. `release.yml` and `build.yml` reuse `ci.yml` or focus on packaging and publishing.
- Keep `name:` short and stable. Renaming a workflow or job renames its status check and breaks branch protection.

## 2. Area and type labels

- PR auto-labeling uses only the 4 top-level workspace labels (`area:core`, `area:ui`, `area:ci`, `area:docs`) via the `area` job in `labels.yml` and `.github/labeler.yml`.
- Finer domain labels (`area:protocol`, `area:store`, `area:mcp`, `area:auth`, `area:chat`) remain available for manual issue triage.
- The `type` job in `labels.yml` syncs `type:*` (`type:feat`, `type:fix`, `type:perf`, `type:refactor`, `type:docs`, `type:test`, `type:task`, `type:chore`, `type:ci`, `type:style`) and `breaking-change` (`!:`) from the PR title prefix.

## 3. Pipeline (`ci.yml`)

`ci.yml` runs on pull requests and pushes to `main`. It ignores `**/*.md`, `docs/**`, `.gitignore`, `LICENSE`, `.vscode/**`, `assets/**`, and `.github/assets/**`.

| Job             | Commands                                                                                                                                                         |
| :-------------- | :--------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `core-mcp`      | `cargo fmt --all -- --check`, `cargo clippy -p alolite-core --all-targets -- -D warnings`, `cargo test -p alolite-core --locked`                                 |
| `frontend`      | `bun scripts/version.ts check`, `bun install --frozen-lockfile`, `bun run check`, `bun test`, `bun run build` (uploads `apps/desktop/dist`)                      |
| `desktop-check` | Downloads `desktop-dist` and runs `cargo check --release --all-targets` inside the GHCR CI container                                                             |
| `windows-check` | Runs on `windows-latest`, downloads `desktop-dist`, and runs `cargo test -p alolite-core --locked` plus `cargo check --release -p alolite-desktop --all-targets` |

- `build.yml` triggers on packaging, Tauri config, and manifest changes (`packaging/**`, `Cargo.toml`, `Cargo.lock`, `apps/desktop/package.json`).

## 4. Required checks and branch protection

Branch protection for `main` is repository configuration, not YAML. Require a pull request, require branches to be up to date, require conversation resolution, and leave force pushes and deletions disabled.

- `CI / Rust Core & MCP`, `CI / Frontend Desktop UI`, `CI / Desktop Tauri Check`, `Security Scan / Trivy`, and `Security Scan / Cargo Deny` are the core required checks.
- Renaming a workflow or job invalidates its required check. Update branch protection in the same change window.

## 5. Release

1. `bun scripts/version.ts check` verifies version consistency across `Cargo.toml`, `crates/*/Cargo.toml`, `apps/desktop/package.json`, and `crates/alolite-desktop/tauri.conf.json`.
2. Pushing a `v*` tag, or dispatching `release.yml` with `tag_name`, runs `release.yml` to build and publish GitHub Release artifacts.
3. Re-running a release is idempotent. Never delete or rewrite an existing published tag or release.

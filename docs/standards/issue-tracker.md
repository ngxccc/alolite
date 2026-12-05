# Issue tracking and triage standards

Issues, specs, and tickets live in GitHub Issues for `ngxccc/alolite`. Use the `gh` CLI for every operation. Local markdown notes under `re-notes/` are evidence, never tickets.

## 1. CLI command conventions

| Operation      | Command                                                                 | Notes                                                                                                          |
| -------------- | ----------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------- |
| Create issue   | `gh issue create --title "..." --label "..." --body-file <file\|->`     | Pass `--parent <num>` for sub-issues, `--type <name>`, or `-T <template>` from `.github/ISSUE_TEMPLATE/`.      |
| View issue     | `gh issue view <number> --comments`                                     | Shows parent, sub-issues progress, and comments; use `--json parent,subIssues,blockedBy,blocking` for scripts. |
| List issues    | `gh issue list --state open --label "<label>"`                          | Supports `--milestone`, `--type`, `--search`, and `--json subIssuesSummary,blockedBy,blocking`.                |
| Link hierarchy | `gh issue edit <parent> --add-sub-issue <child>`                        | Or `--parent <parent>` / `--remove-parent` / `--remove-sub-issue <child>`.                                     |
| Link blockers  | `gh issue edit <issue> --add-blocked-by <blocker>`                      | Also supports `--add-blocking`, `--remove-blocked-by`, `--remove-blocking`.                                    |
| Linked branch  | `gh issue develop <number> --base main --checkout`                      | Creates and links a branch to the issue; list linked branches with `gh issue develop --list <n>`.              |
| Comment        | `gh issue comment <number> --body "..."`                                | Post updates, link PRs, attach evidence (`--body-file -` for multiline).                                       |
| Apply labels   | `gh issue edit <number> --add-label "<label>" --remove-label "<label>"` | Update type, area, priority, or milestone (`-m`).                                                              |
| Close issue    | `gh issue close <number> --comment "..."`                               | Always close with a resolution summary.                                                                        |

## 2. Label taxonomy

### Lifecycle exceptions

State lives in the issue itself (`open`/`closed`), PR links (`Fixes #<id>`), native dependencies (`blockedBy`/`blocking`), and GitHub Projects. Do not maintain `in-progress` / `needs-review` labels.

| Label                | Meaning                                                                                                   |
| :------------------- | :-------------------------------------------------------------------------------------------------------- |
| `status:blocked`     | Waiting on an external dependency, credentials, upstream protocol evidence or another issue.              |
| `status:needs-split` | Issue or PR bundles multiple outcomes/concerns and must be split into atomic items before implementation. |
| `wontfix`            | Closed as out of scope, superseded or rejected.                                                           |

### Type labels for Conventional Commits

`type:feat`, `type:fix`, `type:refactor`, `type:perf`, `type:test`, `type:docs`, `type:chore`, `type:ci`, `type:style`, `type:task`, `type:epic` (parent issue decomposed into native sub-issues; exclude with `-label:type:epic`).

### Area scopes

| Label            | Scope                                                                                                                                    |
| :--------------- | :--------------------------------------------------------------------------------------------------------------------------------------- |
| `area:core`      | Core engine, background runtime, common utilities and services (`crates/alolite-core/src/{core,common,services}`).                       |
| `area:protocol`  | Zalo network protocol, wire codecs, cryptographic handshakes, and message sync (`crates/alolite-core/src/protocol/`).                    |
| `area:auth`      | QR/password login, `session.json`, `zpw_sek` / `zpw_enk`, and trusted device pairing.                                                    |
| `area:net`       | HTTP endpoints, candidate failover, WebSocket framing, `ParamCipher v2`, and `signkey`.                                                  |
| `area:chat`      | Threads, message identity, reactions, recall, forwarding, and history sync.                                                              |
| `area:store`     | SQLite schema, migrations, queries, and local offline cache (`crates/alolite-core/src/storage/`).                                        |
| `area:mcp`       | MCP JSON-RPC protocol over stdio/HTTP, `alolite-mcp` binary, local REST API, and autoreply rules (`crates/alolite-core/src/{mcp,bin}/`). |
| `area:ui`        | Native Tauri v2 host and React desktop frontend (`apps/desktop/`, `crates/alolite-desktop/`).                                            |
| `area:packaging` | Linux (.deb, .rpm, .AppImage, .tar.gz) and Windows (NSIS) packaging under `packaging/`.                                                  |
| `area:assets`    | Desktop icons, SVG branding assets, and reaction graphics under `assets/` and `.github/assets/`.                                         |
| `area:docs`      | Documentation book (`docs/`), ADRs, standards, README, and user guides.                                                                  |
| `area:ci`        | GitHub Actions workflows and CI/CD automation (`.github/workflows/`).                                                                    |
| `area:harness`   | `AGENTS.md`, AI agent tooling, `.omp/`, helper scripts, and Makefile.                                                                    |

### Priority

| Label         | Meaning                                                    |
| :------------ | :--------------------------------------------------------- |
| `priority:p0` | Critical: data loss, credential exposure, complete outage. |
| `priority:p1` | Blocks the next release milestone.                         |
| `priority:p2` | Normal (default).                                          |

## 3. Triage label vocabulary

Canonical vocabulary consumed by `/triage`. Do not introduce synonyms.

| Role              | Repo representation                                                                     |
| :---------------- | :-------------------------------------------------------------------------------------- |
| `needs-triage`    | Default: open issue with no `type:*` / `area:*` label.                                  |
| `needs-info`      | `status:blocked` + a comment naming the missing evidence.                               |
| `ready-for-agent` | `type:*` + `area:*` set, acceptance criteria present, no open blocker.                  |
| `ready-for-human` | `priority:p0` / `priority:p1`, or requires protocol evidence / physical device testing. |
| `wontfix`         | `wontfix` label + closing comment.                                                      |

## 4. Native sub-issues & dependencies protocol

1. Create a child issue directly linked to its parent (populate `--body-file` using the exact headings and bullet syntax from `.github/ISSUE_TEMPLATE/task.yml` or the matching template):

   ```bash
   gh issue create \
     --parent <parent_number> \
     --title "task(<area>): <summary>" \
     --label "type:task,area:<area>" \
     --body-file <path-or-stdin>
   ```

2. Attach or detach an existing issue as a sub-issue or dependency:

   ```bash
   gh issue edit <parent_number> --add-sub-issue <child_number>
   gh issue edit <issue_number> --add-blocked-by <blocker_number>

   ```

3. Inspect hierarchy and blockers:

   ```bash
   gh issue view <parent_number> --json parent,subIssues,subIssuesSummary,blockedBy,blocking

   ```

_(Fallback only on older `gh` binaries without `--parent`/`--add-sub-issue`: `gh api --method POST repos/ngxccc/alolite/issues/<parent>/sub_issues -F sub_issue_id=<child_id>`.)_

## 5. Wayfinding

- **Map ticket.** One issue labeled `wayfinder:map`, holding decisions and the fog tracker.
- **Child tickets.** Labeled `wayfinder:<research|prototype|grilling|task>` and linked via `--parent` / `--add-sub-issue`.
- **Blocking.** Track via `--add-blocked-by` / `--add-blocking`; a ticket is unblocked when every blocker is closed.

## 6. Ticket quality bar

A ticket is actionable only when it follows the matching template under `.github/ISSUE_TEMPLATE/`, which is the **single source of truth (SSOT)** for issue headings, field order, and list syntax. Do not copy or maintain duplicate inline templates in docs.

### Canonical template mapping

| Issue kind                     | Template SSOT                                | Acceptance Criteria format |
| ------------------------------ | -------------------------------------------- | -------------------------- |
| Bug report (`type:fix`)        | `.github/ISSUE_TEMPLATE/bug_report.yml`      | `- [ ]` checklist          |
| Feature request (`type:feat`)  | `.github/ISSUE_TEMPLATE/feature_request.yml` | Plain `-` bullets          |
| Task / chore / refactor / docs | `.github/ISSUE_TEMPLATE/task.yml`            | Plain `-` bullets          |

When creating issues via `gh issue create`, read the target `.github/ISSUE_TEMPLATE/*.yml` file first and mirror its exact section headings and list syntax (or pass `-T <template>` interactively).

### Checklist requirements

- [ ] One-sentence outcome (observable behaviour, not file inventory).
- [ ] Measurable acceptance criteria matching the selected template in `.github/ISSUE_TEMPLATE/`.
- [ ] Verifiable **QC Gates** (`QC-1..QC-N`, scaled to scope) where each item maps to an automated test or explicit check before merge.
- [ ] Affected area label (`area:*`) and type label (`type:*`).
- [ ] Evidence for protocol changes (capture path, `re-notes/` reference, server `error_code`).
- [ ] Explicit non-goals when scope is easy to over-read.

## 7. Native stacked pull requests (`gh stack`)

Use GitHub's native stacked PRs for multi-layer features (e.g., protocol/storage foundation → engine wiring → UI) so each PR stays small and reviewable while GitHub tracks the chain, enforces branch protection against `main`, and cascades rebases as lower layers merge.

- **Install / upgrade:** `gh extension install github/gh-stack` (`gh extension upgrade stack`). Requires `gh >= 2.0` and `git >= 2.36`.
- **Preconditions:** Linear commit history, clean working tree, no active rebase, and no PR in the stack currently queued for merge.

| Operation         | Command                                     | Notes                                                                                           |
| ----------------- | ------------------------------------------- | ----------------------------------------------------------------------------------------------- |
| Initialize stack  | `gh stack init [branches...]`               | Starts local stack tracking from the current branch or explicit bottom-to-top branches.         |
| Add layer         | `gh stack add`                              | Creates a new branch stacked on top of the current layer.                                       |
| Submit stack      | `gh stack submit`                           | Atomically pushes branches, creates/updates PRs with chained bases, and links the GitHub Stack. |
| Sync stack        | `gh stack sync`                             | Fetches, reconciles remote stack, fast-forwards trunk, cascade-rebases, and pushes atomically.  |
| Rebase stack      | `gh stack rebase`                           | Runs a cascading rebase across all layers (use to resolve conflicts interactively).             |
| Push branches     | `gh stack push`                             | Atomic `--force-with-lease` push of active layers without creating/updating PRs.                |
| Link existing PRs | `gh stack link`                             | Links already-open PRs into a GitHub Stack without local tracking.                              |
| Inspect / switch  | `gh stack view` / `gh stack checkout <ref>` | View stack topology or check out by stack number, PR number/URL, or branch name.                |
| Navigate layers   | `gh stack up                                | down                                                                                            | top | bottom | trunk` | Move between layers (`up` = away from trunk, `down` = toward trunk); `gh stack switch` for TUI. |
| Restructure       | `gh stack modify`                           | Interactive drop, fold, insert, rename, or reorder; run `gh stack submit` afterward.            |
| Merge / unstack   | `gh stack merge` / `gh stack unstack`       | Merge one or more layers at once, or detach stack tracking locally and on GitHub.               |

## 8. Security rule

Never paste `session.json`, `zpw_sek`, `zpw_enk`, cookies, IMEI or raw captures containing them into an issue or PR. Redact to `zpw_sek=<redacted>` and attach only sanitized excerpts.

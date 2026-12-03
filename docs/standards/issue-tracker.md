# Issue tracking and triage standards

Issues, specs, and tickets live in GitHub Issues for `ngxccc/alolite`. Use the `gh` CLI for every operation. Local markdown notes under `re-notes/` are evidence, never tickets.

## 1. CLI command conventions

| Operation    | Command                                        | Notes                                    |
| :----------- | :--------------------------------------------- | :--------------------------------------- |
| Create issue | `gh issue create --title "..." --body "..."`   | Use a heredoc for structured bodies.     |
| View issue   | `gh issue view <number> --comments`            | Description, labels and discussion.      |
| List issues  | `gh issue list --state open --label "<label>"` | Filter by lifecycle, type or area.       |
| Comment      | `gh issue comment <number> --body "..."`       | Post updates, link PRs, attach evidence. |
| Apply labels | `gh issue edit <number> --add-label "<label>"` | Update type/area/priority.               |
| Close issue  | `gh issue close <number> --comment "..."`      | Always close with a resolution summary.  |

## 2. Label taxonomy

### Lifecycle exceptions

State lives in the issue itself (`open`/`closed`), PR links (`Fixes #<id>`) and GitHub Projects. Do not maintain `in-progress` / `needs-review` labels.

| Label                | Meaning                                                                                                   |
| :------------------- | :-------------------------------------------------------------------------------------------------------- |
| `status:blocked`     | Waiting on an external dependency, credentials, upstream protocol evidence or another issue.              |
| `status:needs-split` | Issue or PR bundles multiple outcomes/concerns and must be split into atomic items before implementation. |
| `wontfix`            | Closed as out of scope, superseded or rejected.                                                           |

### Type labels for Conventional Commits

`type:feat`, `type:fix`, `type:refactor`, `type:perf`, `type:test`, `type:docs`, `type:chore`, `type:ci`, `type:style`, `type:task`.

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

## 4. Native sub-issues protocol

1. Create the child following the fields and bullet syntax in `.github/ISSUE_TEMPLATE/task.yml` (the SSOT for task bodies):

   ```bash
   gh issue create --title "task(<area>): <summary>" --label "type:task,area:<area>" --body "$(cat <<'EOF'
   ### Outcome
   <One-sentence observable behaviour or state when complete.>

   ### Context
   <Child task context or sub-problem specification.>

   ### Acceptance Criteria
   - <Specific verifiable condition>

   ### Non-goals
   - <Explicit boundaries>
   EOF
   )"
   ```

2. Link it to the parent:

   ```bash
   CHILD_ID=$(gh api repos/ngxccc/alolite/issues/<child_number> --jq .id)
   gh api --method POST repos/ngxccc/alolite/issues/<parent_number>/sub_issues -F sub_issue_id=$CHILD_ID
   ```

3. Query children:

   ```bash
   gh api repos/ngxccc/alolite/issues/<parent_number>/sub_issues \
     --jq '.[] | "#\(.number): \(.title)"'
   ```

## 5. Wayfinding

- **Map ticket.** One issue labeled `wayfinder:map`, holding decisions and the fog tracker.
- **Child tickets.** Labeled `wayfinder:<research|prototype|grilling|task>` and linked as native sub-issues.
- **Blocking.** Use native issue dependencies; a ticket is unblocked when every blocker is closed.

## 6. Ticket quality bar

A ticket is actionable only when it follows the matching template under `.github/ISSUE_TEMPLATE/`, which is the single source of truth for issue body structure:

### Canonical template mapping

| Issue kind                     | Template SSOT                                | Acceptance Criteria format |
| :----------------------------- | :------------------------------------------- | :------------------------- |
| Bug report (`type:fix`)        | `.github/ISSUE_TEMPLATE/bug_report.yml`      | `- [ ]` checklist          |
| Feature request (`type:feat`)  | `.github/ISSUE_TEMPLATE/feature_request.yml` | Plain `- ` bullets         |
| Task / chore / refactor / docs | `.github/ISSUE_TEMPLATE/task.yml`            | Plain `- ` bullets         |

When creating issues via `gh issue create`, mirror the exact headings and list syntax defined in the matching `.github/ISSUE_TEMPLATE/*.yml` file (do not invent `- [ ]` checkboxes where the template uses plain `- ` bullets).

### Checklist requirements

- [ ] One-sentence outcome (observable behaviour, not file inventory).
- [ ] Measurable acceptance criteria matching the selected template in `.github/ISSUE_TEMPLATE/`.
- [ ] Affected area label (`area:*`) and type label (`type:*`).
- [ ] Evidence for protocol changes (capture path, `re-notes/` reference, server `error_code`).
- [ ] Explicit non-goals when scope is easy to over-read.

### CLI heredoc creation template

Mirror the fields of `.github/ISSUE_TEMPLATE/feature_request.yml` or `.github/ISSUE_TEMPLATE/task.yml` (or `.github/ISSUE_TEMPLATE/bug_report.yml` for bugs):

```bash
gh issue create \
  --title "<type>(<area>): <summary>" \
  --label "type:<type>,area:<area>" \
  --body "$(cat <<'EOF'
### Outcome
...

### Context
...

### Acceptance Criteria
- ...

### Non-goals
- ...
EOF
)"
```

## 7. Security rule

Never paste `session.json`, `zpw_sek`, `zpw_enk`, cookies, IMEI or raw captures containing them into an issue. Redact to `zpw_sek=<redacted>` and attach only sanitized excerpts.

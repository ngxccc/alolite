# Git flow and pull request standards

## 1. Branch naming

| Prefix                 | Use                                                         |
| :--------------------- | :---------------------------------------------------------- |
| `feature/<kebab-name>` | New capability.                                             |
| `fix/<kebab-name>`     | Bug fix.                                                    |
| `hotfix/<kebab-name>`  | Production patch, branched from the release tag.            |
| `core/<kebab-name>`    | Architecture, schema, protocol or crypto refactor (Tier 3). |
| `docs/<kebab-name>`    | Documentation only.                                         |
| `chore/<kebab-name>`   | Tooling, deps, CI.                                          |

- Branch from `main`; keep branches short-lived.
- One logical change per branch. Do not mix formatting sweeps with behaviour changes.
- Rebase on `main` before opening the PR; no merge commits inside a feature branch.

## 2. Conventional commits

**Format.** Use `<type>(<scope>): <summary>`. Keep headers to 72 characters or fewer in imperative mood without a trailing period.

| Type       | Use                               |
| :--------- | :-------------------------------- |
| `feat`     | New user-visible capability.      |
| `fix`      | Bug fix.                          |
| `refactor` | Behaviour-preserving restructure. |
| `perf`     | Performance.                      |
| `test`     | Tests only.                       |
| `docs`     | Documentation.                    |
| `chore`    | Build, deps, tooling.             |
| `ci`       | Workflows, packaging.             |
| `style`    | Formatting only.                  |

Use lowercase, module-aligned scopes: `auth`, `core`, `net`, `chat`, `media`, `mcp`, `ui`, `store`, `crypto`, `session`, `ci`, `docs`, `harness`.

```
feat(chat): add quote-reply rendering
fix(session): clear expired zpw_sek before QR re-login
refactor(store): move schema bootstrap into versioned migrations
```

Rules:

- Body explains **why**, not a file list; use concise `-` bullets.
- Each commit is one atomic, buildable change.
- Breaking protocol/schema changes use `!` and an ADR link in the body: `feat(store)!: ...`.

## 3. Adaptive 3-tier PR matrix

| Tier                   | Scope & risk                                                       | Requirements                                                                                                   |
| :--------------------- | :----------------------------------------------------------------- | :------------------------------------------------------------------------------------------------------------- |
| **Tier 1: Patch**      | Typo, comment, docs, dependency bump with no API change.           | One-sentence summary, CI green.                                                                                |
| **Tier 2: Standard**   | Feature, bugfix, refactor, test.                                   | Conventional Commits, PR body matching `.github/PULL_REQUEST_TEMPLATE.md`, tests pass, no new clippy warnings. |
| **Tier 3: Enterprise** | Protocol/cipher/schema change, breaking change, release packaging. | Atomic commits, ADR/RFC link, protocol evidence, human audit, manual verification steps.                       |

### Standard PR body schema (`.github/PULL_REQUEST_TEMPLATE.md`)

Every PR opened against `main` must follow [`.github/PULL_REQUEST_TEMPLATE.md`](../../.github/PULL_REQUEST_TEMPLATE.md) as the single source of truth (`## Summary`, `## Context`, `## Evidence`, `## Checklist`), enforced automatically on PR open/edit by `.github/workflows/pr-format.yml` (`scripts/pr-format-check.ts`) with all checklist items checked (`- [x]`). Do not duplicate the template inline in documentation.

Tier 3 also requires an ADR link in `## Summary`, a protocol capture or evidence reference (`re-notes/...`), and a rollback note for schema or protocol changes under `## Evidence`.

## 4. Human audit and verification protocol

1. **Inspection and proposal only.** Before committing, run `git status` and `git diff`; propose the atomic commit slicing plan and show the formatted Conventional Commit messages.
2. **No secrets in the diff.** Verify `session.json`, `*.db`, `dump/`, `qr.png`, and logs are untracked.
3. **Explicit confirmation required.** Never run `git commit` or `git push` until a human approves.
4. **No hook bypass.** Never use `--no-verify` unless the human approves and the reason is recorded.
5. **Atomic sequencing.** Sequence multi-step sweeps or migrations into small verifiable units that each end in a passing check before starting the next.
6. **Commit bodies** use short bullet points, not paragraphs.

## 5. Review checklist

- [ ] Branch name matches the prefix table.
- [ ] Commits are atomic and conventional; header ≤ 72 chars.
- [ ] `cargo fmt --all` and `cargo clippy` clean for touched code.
- [ ] `cargo test --locked` passes.
- [ ] Docs/standards updated when behaviour or conventions change.
- [ ] ADR added or referenced for Tier 3 decisions.
- [ ] No secrets, logs, databases or capture dumps committed.
- [ ] PR body follows the tier requirement.

## 6. Releases

- Release tags follow `v<major>.<minor>.<patch>`; `v*` triggers `.github/workflows/release.yml`.
- A release PR must list the artifact matrix and the tested platforms.
- Never tag from a dirty worktree or an unsigned-off CI run.

---
status: Accepted
date: 2026-12-01
deciders: ngxc
---

# 9. Bun workspace and single root lockfile

## Context

The repository maintains two separate Bun lockfiles (`bun.lock` at 982 bytes, untouched since 2026-11-09, and `apps/desktop/bun.lock` at 55 KB) with no `workspaces` field in the root `package.json`. CI installs only inside `apps/desktop` via `bun install --frozen-lockfile`. That leaves the root `bun.lock` unverified while root scripts (`lint:scripts`, `format:md`, `format:scripts`) reach across the directory boundary into `./apps/desktop/node_modules/.bin/oxlint` and `oxfmt`, and `@types/bun` is declared separately in both manifests.

- **Target module.** `package.json`, `bun.lock`, `apps/desktop/package.json`, `.github/workflows/ci.yml`
- **Spec reference.** `docs/design/architecture-deepening-train.md`

## Decision

Adopt Bun workspaces at the repository root (`"workspaces": ["apps/desktop"]` in `package.json`), delete `apps/desktop/bun.lock`, consolidate dependency resolution into the single root `bun.lock`, and run a single root `bun install --frozen-lockfile` in CI.

## Positive consequences

- Eliminates stale lockfile drift and duplicate `@types/bun` resolution between root scripts and `apps/desktop`.
- Removes hardcoded `./apps/desktop/node_modules/.bin/` paths from root `package.json` scripts.
- Aligns JavaScript and TypeScript tooling with the single root `Cargo.lock` established in `ADR-0004`.

## Negative consequences and risks

- CI jobs and local contributors must run `bun install` at the repository root instead of inside `apps/desktop/`.
- Workspace hoisting places `node_modules/` at the root, so `.gitignore` and script paths must resolve hoisted binaries.

## Explicit tradeoffs

- **Single root lockfile vs. isolated desktop lockfile.** Accept root hoisting in exchange for one lockfile, one CI install step, and consistent toolchain binaries (`oxlint`, `oxfmt`, `@types/bun`) across `scripts/` and `apps/desktop/`.
- **Bun workspaces vs. monorepo task runner (Turborepo).** Skip Turborepo because the repository has only one TypeScript app (`apps/desktop`) and utility scripts (`scripts/`).

## Summary

<!-- Concise explanation of what this PR changes and the technical rationale -->

## Context

- Resolves: # <!-- If closing an issue, e.g. Resolves: #123 -->
- Relates to: # <!-- If referencing an issue without closing -->
- None <!-- If standalone change -->

## Evidence

- **Platform(s) Tested**:
  - Architecture: [ ] x86_64 [ ] aarch64
  - Display Server: [ ] Wayland [ ] X11
  - Distribution: <!-- e.g. Arch, Ubuntu 24.04, Fedora 40 -->
- **Evidence**:
  - Output / Screenshots / Test logs: <!-- Attach screenshots for UI changes, or paste cargo test output -->

## Checklist

- [ ] `cargo test` passes locally.
- [ ] No proprietary binaries, secrets, or generated files (`target/`, `dist/`, `session*.json`) are committed.
- [ ] No RE code violates the Clean-Room & IP guidelines in `LEGAL.md` and `docs/standards/compliance-and-ip.md`.
- [ ] If this is a `feat` PR touching Rust or Desktop production code, matching E2E test(s) are included per `docs/standards/e2e-testing.md` (or an explicit `E2E-Exempt: <reason>` line is provided in the PR body).
- [ ] Documentation updated if introducing new features, flags, or configuration options.

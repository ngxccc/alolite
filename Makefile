.PHONY: all dev dev-desktop build build-desktop mcp test lint-js lint check deny fmt docs package clean version-check version-bump release help

all: dev-desktop

help:
	@echo "AloLite development commands:"
	@echo "  make dev-desktop   - Build frontend & run AloLite Tauri desktop app"
	@echo "  make mcp           - Run AloLite MCP stdio server"
	@echo "  make build         - Build headless MCP server binary (alolite-mcp)"
	@echo "  make build-desktop - Build frontend & Tauri desktop binary (alolite-desktop)"
	@echo "  make test          - Run Rust workspace tests + desktop TypeScript tests"
	@echo "  make lint-js       - Check architecture/scripts, formatting & desktop UI"
	@echo "  make lint          - Check Rust clippy and lint-js"
	@echo "  make fmt           - Format Rust workspace, Desktop UI, scripts & Markdown docs"
	@echo "  make docs          - Build and open alolite-core private Rustdoc in browser"
	@echo "  make package       - Build all Linux packages (.deb, .rpm, .AppImage, .tar.gz)"
	@echo "  make version-check - Verify all workspace manifests agree on version"
	@echo "  make version-bump  - Bump version across manifests (e.g. make version-bump VERSION=0.1.1)"
	@echo "  make release       - Cut release: bump, changelog, tag (e.g. make release VERSION=minor)"
	@echo "  make clean         - Clean build artifacts and dist/"
	@echo "  make deny          - Run cargo-deny supply-chain checks (advisories, licenses, bans, sources)"
	@echo "  make check         - Build desktop and cargo check release all target"

dev-desktop:
	cd apps/desktop && bun run build
	cargo run -p alolite-desktop --bin alolite-desktop -- --dev

mcp:
	cargo run -p alolite-core --bin alolite-mcp

build:
	cargo build --release -p alolite-core --bin alolite-mcp

build-desktop:
	cd apps/desktop && bun run build
	cargo build --release -p alolite-desktop --bin alolite-desktop
test:
	cargo test --locked
	cd apps/desktop && bun test

lint-js:
	bun run version:check
	bun run check:arch
	bun run lint:scripts
	bun run test:scripts
	bun run format:check
	cd apps/desktop && bun run check

lint: lint-js
	cargo clippy --workspace --all-targets -- -D warnings

fmt:
	cargo fmt --all
	cd apps/desktop && bun run format
	bun run format

docs:
	cargo doc -p alolite-core --no-deps --document-private-items --open

package:
	cargo xtask package-linux --verify

clean:
	cargo clean
	rm -rf dist/ target/ apps/desktop/dist/

version-check:
	bun scripts/version.ts check

version-bump:
	bun scripts/version.ts bump $(VERSION)

release:
	bun scripts/release.ts $(VERSION)

deny:
	cargo deny check

check:
	cd apps/desktop && bun run build
	cargo check --release --all-targets

e2e-video-local:
	cargo test --locked -p alolite-core --test video_pipeline_e2e -- --include-ignored --nocapture
	cd apps/desktop && bun run test:e2e

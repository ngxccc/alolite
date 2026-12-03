---
status: Accepted
date: 2026-11-07
deciders: ngxccc
---

# 1. Pure-Rust trusted device protocol implementation

## Context

To support direct 1-1 end-to-end messaging and resolve Zalo server `error_code: 10002` (group not found or companion authorization required), AloLite requires the Trusted Device Protocol.

The official Zalo client ships this logic inside an isolated WebAssembly binary:

- **File**: `trusted_device_protocol_bg.97af2bf51fb002cefc5a888e932bcab2.wasm` (SHA-256: `716f0a0637...`)
- **Size**: 346 KB, 331 functions, stripped symbols.
- **Target Module**: `crates/alolite-core/src/protocol/auth/trust/`
- **Evidence**: `re-notes/10-trusted-device-and-bio-sync.md` §1.2.1, `re-notes/11-trusted-device-protocol.md`

Analysis across official Linux, Windows (`Zalo-Win-26.11.10.7z`), and macOS Universal (`Zalo 26.11.10.dmg`) packages showed that no native binary library exists; all desktop platforms run this protocol via WebAssembly. Per AloLite core principles (zero Node.js, zero Electron, pure native Rust executable) and Clean-Room IP Standards (`docs/standards/compliance-and-ip.md`), AloLite cannot bundle or execute proprietary WASM runtimes or embed proprietary WASM blobs.

## Decision

Re-implement the entire Trusted Device Protocol in clean-room pure Rust under `src/protocol/auth/trust/` without external code generators or runtime WASM dependencies:

1. **Curve25519 and XEdDSA.** Use `curve25519-dalek 4` (with the `digest` feature) and `sha2` to implement Signal-compatible 33-byte Curve25519 public keys (`0x05` Djb type) and 64-byte XEdDSA signatures ($R \parallel s$) with the Edwards sign-bit packed into bit 7 of the last byte.
2. **Protobuf codec.** Implement a zero-dependency, zero-allocation-where-possible protobuf reader and writer in `wire.rs` matching the wire semantics observed via differential fuzzing against the reference WASM.
3. **basE91.** Implement the standard basE91 text codec in pure Rust for the `"Z1@"` QR payload in `base91.rs`.
4. **Security and zeroization.** Implement `Zeroize` and `ZeroizeOnDrop` for all private scalars and linking secrets. Use constant-time comparison (`subtle::ConstantTimeEq`) for all MAC and signature checks.
5. **Testing and verification.** Keep deterministic known-answer test cases in `tests/fixtures/trusted_device_kat.json` and integration tests in `tests/protocol_trusted_device.rs`.

### Compliance and invariants

- **INV-1.** All companion public keys must start with byte `0x05` and measure 33 bytes.
- **INV-2.** Private keys must be clamped per RFC 7748 before scalar operations.
- **INV-3.** Linking MACs must be verified in constant time before parsing inner metadata keys.
- **INV-4.** Device list companions are ordered by `companion_id` ascending, and duplicates resolve as last-write-wins.
- **INV-5.** The QR2 companion flow MUST only be offered when the login-time server flag `getServerInfo` (`setttings.authen.trusted_device.qr_format_trust_device`) is `1`. With `0` (all live auth hosts as of 2026-11-07), the client MUST fall back to plain QR1, matching the reference client. `ZALO_QR_TRUSTED=1|0` is the only sanctioned override for protocol experiments.

### Deployment status (2026-11-07)

The module is complete and offline-verified with known-answer and integration tests, but remains inactive in production. Zalo servers report `qr_format_trust_device = 0`, so the companion-linking QR and the mobile biometric authorization it triggers cannot run end to end.

## Positive Consequences

- **Zero WASM or JS dependency.** Native execution speed, instant startup, and zero runtime memory overhead from WASM interpreters.
- **Clean-room implementation.** Derived from black-box differential testing and wire observations only.
- **Portability.** Compiles across Linux (`x86_64`, `aarch64`), Windows, and macOS without extra native C dependencies.

## Negative Consequences / Risks

- Future protocol updates from upstream Zalo require re-verifying against updated official packages using the REA test script (`re-notes/11-trusted-device-protocol.md`).

## Explicit Tradeoffs

- **Clean-room pure Rust vs. bundled proprietary WASM.** Accept maintaining an independent Curve25519, XEdDSA, Protobuf, and basE91 implementation in Rust rather than embedding a WASM runtime or proprietary `.wasm` binary to preserve clean-room IP compliance and zero-JS desktop binaries.

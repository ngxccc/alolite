<div align="center">

<img src=".github/assets/logo.svg" alt="AloLite, lightweight native desktop messaging client" width="180" />

# AloLite

**A fast, lightweight, native desktop messaging client written in Rust**  
_No Node.js at runtime • No Electron • No Chromium bloat_

[![Rust](https://img.shields.io/badge/Rust-1.100+-DEA584?logo=rust&logoColor=white)](https://www.rust-lang.org)
[![Tauri v2](https://img.shields.io/badge/Tauri-v2.0-24C8DB?logo=tauri&logoColor=white)](https://tauri.app)
[![TypeScript](https://img.shields.io/badge/TypeScript-6.0-007ACC?logo=typescript&logoColor=white)](https://www.typescriptlang.org)
[![React](https://img.shields.io/badge/React-19.3-61DAFB?logo=react&logoColor=black)](https://react.dev)
[![Tailwind CSS v4](https://img.shields.io/badge/Tailwind_CSS-v4.3-38B2AC?logo=tailwindcss&logoColor=white)](https://tailwindcss.com)
[![Bun](https://img.shields.io/badge/Bun-1.4-000000?logo=bun&logoColor=white)](https://bun.sh)
[![Vite](https://img.shields.io/badge/Vite-8.3-646CFF?logo=vite&logoColor=white)](https://vitejs.dev)
[![Tokio](https://img.shields.io/badge/Tokio-Async-FF4088?logo=rust&logoColor=white)](https://tokio.rs)
[![SQLite](https://img.shields.io/badge/SQLite-rusqlite-003B57?logo=sqlite&logoColor=white)](https://www.sqlite.org)
[![Platform](https://img.shields.io/badge/Platform-Linux_x64_%7C_Windows_x64-FCC624?logo=gnubash&logoColor=black)](https://www.kernel.org)
[![License: Source-Available](https://img.shields.io/badge/License-Source--Available-blue.svg)](LICENSE)

</div>

AloLite is a desktop messaging client written in Rust and Tauri v2. It connects directly to upstream messaging endpoints without intermediate proxies. Protocol state machines, cryptographic operations, and SQLite caches live in a UI-independent Rust core. Base memory usage stays under 40 MB.

> [!WARNING]
> **Legal notice and trademark disclaimer**  
> AloLite is an independent third-party open-source project and is not affiliated with, sponsored by, or endorsed by VNG Corporation. "Zalo" is a registered trademark of VNG Corporation; all references in this repository are made under Nominative Fair Use for technical interoperability research on Linux. See [`docs/LEGAL.md`](docs/LEGAL.md).

---

## Screenshots

|                                  Chat & Thread Management                                  |                                           Contacts                                            |
| :----------------------------------------------------------------------------------------: | :-------------------------------------------------------------------------------------------: |
| <img src=".github/assets/screenshot-chat.png" alt="AloLite chat interface" width="100%" /> | <img src=".github/assets/screenshot-contacts.png" alt="AloLite contacts view" width="100%" /> |

|                                            Settings                                             |                                        Sign-in & Account Switcher                                         |
| :---------------------------------------------------------------------------------------------: | :-------------------------------------------------------------------------------------------------------: |
| <img src=".github/assets/screenshot-settings.png" alt="AloLite settings dialog" width="100%" /> | <img src=".github/assets/screenshot-login.png" alt="AloLite QR sign-in and saved accounts" width="320" /> |

---

## Features

**Sign-in and session**

- QR-code or password sign-in; Trusted Device flow implemented in pure Rust.
- Automatic session save and restore on startup; session expiry (`zpw_sek`) is handled without freezing the app.
- Switch between multiple saved accounts.

**Conversations and messages**

- Friends, groups, and recent conversations, with diacritic-insensitive search.
- Text, replies, forward, recall, delete-for-me, reactions, stickers, images, chunked file uploads, and link previews.
- Unread counters, mark-as-unread, mute, pin, hide, and delete conversations; `@` mention detection.
- Real-time delivery over WebSocket and long-polling.

**Local data**

- Messages and threads are stored in SQLite for offline reading.
- History sync from the phone (Sync V1 and V2, `ZDB4.0` container) and import from older data directories.
- Data lives in `$XDG_DATA_HOME/alolite` (default `~/.local/share/alolite`) with `0700` directory and `0600` file permissions on Linux, and in `%LOCALAPPDATA%\alolite` (fallback `%APPDATA%\alolite`) on Windows.

**Integration and automation**

- Headless MCP stdio server (`alolite-mcp`) for AI agents. It exposes `zalo_status`, `zalo_list_threads`, `zalo_get_messages`, `zalo_search_messages`, `zalo_send_message`, and `zalo_configure_autoreply`.
- Optional embedded local REST and MCP HTTP server when launching desktop (`alolite-desktop --api-port <PORT>`).
- 1-1 ZRTC voice calls are supported on Linux via `libopus` and PulseAudio or PipeWire, and are disabled in the Windows Desktop MVP.
- Rule-based auto-reply, light/dark/system themes, and update checks against GitHub Releases.

**Security**

- Every outbound request goes through one path: params, then `ParamCipher v2`, then `signkey`, and finally session cookies.
- A Privacy Guard keeps session keys, cookies, IMEI, and sensitive content out of logs.

---

## Installation and runtime packages

### Linux

Install the latest Linux release (`.deb` on Debian and Ubuntu, `.rpm` on Fedora and RHEL, `.AppImage` on Arch and other distributions):

```bash
curl -fsSL https://raw.githubusercontent.com/ngxccc/alolite/main/scripts/install.sh | bash
```

Install a specific version or uninstall:

```bash
curl -fsSL https://raw.githubusercontent.com/ngxccc/alolite/main/scripts/install.sh | bash -s -- --version v0.3.0
curl -fsSL https://raw.githubusercontent.com/ngxccc/alolite/main/scripts/install.sh | bash -s -- --uninstall
```

AloLite renders its interface through the system WebKitGTK 4.1 WebView instead of bundling Chromium or Electron.

<details>
<summary><b>Distribution packages and system dependencies (Debian, Ubuntu, Fedora, Arch)</b></summary>
<br>

### 1. WebView and GUI libraries (required)

| Distribution                           | Command                                                         |
| :------------------------------------- | :-------------------------------------------------------------- |
| Debian / Ubuntu / Linux Mint / Pop!_OS | `sudo apt install libgtk-3-0 libwebkit2gtk-4.1-0 libsoup-3.0-0` |
| Fedora / RHEL / Rocky                  | `sudo dnf install gtk3 webkit2gtk4.1 libsoup3`                  |
| Arch / Manjaro / EndeavourOS           | `sudo pacman -S gtk3 webkit2gtk-4.1 libsoup3`                   |

> **Note.** Installing the official `.deb` or `.rpm` release package pulls these dependencies automatically.

### 2. Video playback (GStreamer)

WebKitGTK plays inline `<video>` through GStreamer. AloLite checks for `qtdemux` (MP4 demuxer) and `autoaudiosink` elements at startup and shows a hint in chat when they are absent.

| Distribution                           | Command                                                                                                            |
| :------------------------------------- | :----------------------------------------------------------------------------------------------------------------- |
| Debian / Ubuntu / Linux Mint / Pop!_OS | `sudo apt install gstreamer1.0-plugins-base gstreamer1.0-plugins-good gstreamer1.0-plugins-bad gstreamer1.0-libav` |
| Fedora / RHEL / Rocky                  | `sudo dnf install gstreamer1-plugins-base gstreamer1-plugins-good gstreamer1-plugins-bad-free gstreamer1-libav`    |
| Arch / Manjaro / EndeavourOS           | `sudo pacman -S gst-plugins-base gst-plugins-good gst-plugins-bad gst-libav`                                       |

- `gst-plugins-base` provides core pipeline elements, `gst-plugins-good` and `gst-plugins-bad` provide MP4/WebM demuxers, and `gst-libav` provides H.264/AAC decoders used by chat media.
- On Fedora, stock `gstreamer1-libav` may lack H.264 for patent reasons; enable [RPM Fusion](https://rpmfusion.org/) and install its `ffmpeg`/`gstreamer1-plugin-libav` packages.
- Verify the installation:

  ```bash
  gst-inspect-1.0 --exists qtdemux && echo "mp4 demuxer: ok"
  gst-inspect-1.0 --exists autoaudiosink && echo "audio sink: ok"
  gst-inspect-1.0 avdec_h264 >/dev/null && echo "h264 decoder: ok"
  ```

### 3. Optional desktop helpers

| Purpose                   | Debian / Ubuntu      | Fedora                   | Arch                 |
| :------------------------ | :------------------- | :----------------------- | :------------------- |
| File dialogs              | `zenity`             | `zenity`                 | `zenity`             |
| Clipboard (X11 / Wayland) | `xclip wl-clipboard` | `xclip wl-clipboard`     | `xclip wl-clipboard` |
| Vietnamese-capable fonts  | `fonts-noto-core`    | `google-noto-sans-fonts` | `noto-fonts`         |

These match the `Recommends` of the `.deb`/`.rpm` packages.

> **Wayland GPU / DMA-BUF note.** `alolite-desktop` uses WebKitGTK's default GPU/DMA-BUF compositing on Wayland for smooth UI and media rendering. If you hit a blank or black WebView screen on affected drivers or compositors (for example, some NVIDIA + Hyprland setups), opt into software compositing with `WEBKIT_DISABLE_DMABUF_RENDERER=1 alolite-desktop`.

</details>

### Windows

Download `alolite-<version>-setup-windows-x86_64.exe` from [GitHub Releases](https://github.com/ngxccc/alolite/releases). The NSIS installer installs per-user into `%LOCALAPPDATA%` (no administrator UAC prompt required) and renders the UI via the system Microsoft Edge WebView2 runtime.

> **Note.** Voice calls are not yet enabled in the Windows MVP; chat, media, history sync, and settings work natively.

---

## Build from source

```bash
git clone https://github.com/ngxccc/alolite
cd alolite
make dev-desktop        # builds the UI, then runs alolite-desktop
```

<details>
<summary><b>Prerequisites, CLI modes, and build matrix</b></summary>
<br>

### Toolchain requirements

- Rust 1.100+ (edition 2021)
- [Bun](https://bun.sh) (only required to compile static frontend assets; the final binary contains no Node.js runtime)
- `mold` and `clang` (configured in `.cargo/config.toml` for fast native linking)
- Tauri v2 build dependencies:

| Distribution    | Command                                                                                                                                                                                  |
| :-------------- | :--------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Debian / Ubuntu | `sudo apt install build-essential pkg-config mold clang libssl-dev libgtk-3-dev libwebkit2gtk-4.1-dev libsoup-3.0-dev librsvg2-dev libayatana-appindicator3-dev libxdo-dev patchelf`     |
| Fedora          | `sudo dnf install gcc gcc-c++ pkgconf-pkg-config mold clang openssl-devel gtk3-devel webkit2gtk4.1-devel libsoup3-devel librsvg2-devel libappindicator-gtk3-devel libxdo-devel patchelf` |
| Arch            | `sudo pacman -S --needed base-devel mold clang openssl gtk3 webkit2gtk-4.1 libsoup3 librsvg libappindicator-gtk3 xdotool patchelf`                                                       |

See the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) for the authoritative list.

### Command-line and MCP modes

```bash
cargo run -p alolite-core --bin alolite-mcp                              # Headless MCP server over stdio
cargo run -p alolite-core --bin alolite-mcp -- --help                    # MCP server options
cargo run -p alolite-desktop --bin alolite-desktop -- --api-port 18128   # Desktop + local REST/MCP HTTP
```

### Build, test, package

| Task                                                    | Command                                                               |
| :------------------------------------------------------ | :-------------------------------------------------------------------- |
| Build core and MCP binary                               | `cargo build`                                                         |
| Release build                                           | `cargo build --release --bin alolite-mcp --bin alolite-desktop`       |
| Rust tests                                              | `cargo test --locked`                                                 |
| UI tests                                                | `(cd apps/desktop && bun run typecheck && bun test && bun run build)` |
| Format                                                  | `cargo fmt --all`                                                     |
| Lint                                                    | `cargo clippy --workspace --all-targets -- -D warnings`               |
| Linux packages (`.deb`, `.rpm`, `.AppImage`, `.tar.gz`) | `make package`                                                        |
| Windows NSIS installer                                  | `cargo xtask package-windows --verify`                                |

`make help` lists every available command.

</details>

---

## Architecture

```text
crates/alolite-core/      UI-independent core: CoreEngine, protocol/, storage/, mcp/, services/, and alolite-mcp binary
crates/alolite-desktop/   alolite-desktop binary: Tauri v2 host wrapping alolite-core
apps/desktop/             React + TypeScript UI (src/{app,shared,features})
docs/                     Engineering standards, ADRs, design, legal
packaging/                Linux (.deb, .rpm, .AppImage, .tar.gz) and Windows (NSIS installer) packaging
```

The workspace enforces these boundaries:

- `protocol/` is the pure protocol layer (HTTP, WebSocket, crypto). It knows nothing about SQLite or `MessageStore`.
- `storage/` handles only SQLite and `threads_cache.json`. It never touches the network.
- `CoreEngine` composes `protocol/` and `storage/`. The UI only invokes Tauri commands and renders `CoreEventDto`s, so blocking work never runs on the UI thread.
- All hosts live in `protocol/endpoints.rs`, and all HTTP command IDs live in `protocol/registry/`.

See [`docs/adr/`](docs/adr/) and [`docs/standards/`](docs/standards/) for details.

---

## Documentation

> Online documentation book is published at [https://ngxccc.github.io/alolite/](https://ngxccc.github.io/alolite/).

| Document                             | Contents                                                                                |
| :----------------------------------- | :-------------------------------------------------------------------------------------- |
| [`AGENTS.md`](AGENTS.md)             | Operating guide for humans and AI agents: commands, architecture map, non-negotiables   |
| [`docs/standards/`](docs/standards/) | API, SQLite, concurrency, testing, security, commit and PR standards                    |
| [`docs/adr/`](docs/adr/)             | Architecture decisions (Trusted Device, `protocol/` boundaries, Tauri, Cargo workspace) |
| [`GLOSSARY.md`](GLOSSARY.md)         | Domain glossary                                                                         |

---

## Contributing

Read [`CONTRIBUTING.md`](CONTRIBUTING.md), [`AGENTS.md`](AGENTS.md), and [`docs/standards/git-flow-and-pr-matrix.md`](docs/standards/git-flow-and-pr-matrix.md) before opening a PR. Use prefixed branches (`feature/`, `fix/`, `core/`), follow Conventional Commits, and never commit `session.json`, `*.db`, cookies, `zpw_sek`, `zpw_enk`, IMEI, or capture dumps.

Any change to protocol parameters, signatures, frame IDs, or the cipher flow needs evidence (a capture or note) plus a test or a documented manual verification.

---

## Legal and acceptable use

- This is a clean-room project. No third-party source code, artwork, icons, stickers, or fonts are shipped in this repository. See [`docs/LEGAL.md`](docs/LEGAL.md).
- Use it only with your own lawful account. Automated spam, harassment, scraping other users' data, or circumventing the service's rate limits is prohibited.
- No ads, no telemetry, no monetization.

## License

Licensed under the [Alolite Source-Available & Non-Commercial License](LICENSE). Personal, non-commercial, and technical research use only.

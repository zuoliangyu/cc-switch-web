# CC Switch Web

[中文](README.md) | English | [日本語](README_JA.md)

## Overview

CC Switch Web is the web branch repository of [cc-switch](https://github.com/farion1231/cc-switch), carrying the web-oriented implementation and branch-specific customizations of CC Switch.

CC Switch Web shows no sponsor or partner tags, badges, stars, hearts, special highlighting, or preferential placement for providers. Saved provider lists use case-insensitive A–Z display-name order, without manual ranking by drag and drop. Presets for adding a provider are grouped into sign-in, vendor, third-party, cloud, local, and plugin sections, A–Z by display name within each group, with one row per provider for its regions and plans. Failover queues retain their routing priority.

Architecture and positioning:

- Frontend: Web
- Backend: local Rust service
- Access pattern: browser opens `http://localhost:xxxx`
- Targets: Windows, macOS, Linux, and headless Linux servers

## Usage

CC Switch Web runs a local Rust service so you can manage and one-click switch provider configurations for Claude, Claude Desktop, Codex, Gemini, Grok Build, OpenCode, OpenClaw, Hermes, Pi, MiniMax Code, and other AI coding tools from your browser.

Capabilities already available on the Web branch:

- Provider management for Claude, Claude Desktop, Codex, Gemini, Grok Build, OpenCode, OpenClaw, Hermes, Pi, and MiniMax Code
- MiniMax Code providers/models (native `custom_provider`), MCP, Skills, global instructions (`AGENTS.md`), read-only session history, and usage import; deleting sessions stays in the native MiniMax Code app
- Pi Provider, Prompts, Skills, Sessions, and Usage support; Pi keeps ownership of `/login`, `auth.json`, the default Provider/Model, proxying, failover, and managed OAuth
- Providers, MCP, sessions, and usage import for Kimi Code, Antigravity, Oh My Pi, and DeepSeek Harness; Antigravity official account switching relies on the server's system credential store (macOS Keychain, Windows Credential Manager, or Secret Service in a desktop session on Linux)
- Step Code providers, MCP, Skills, prompts, sessions, and usage import, plus Step Plan official account switching and quota
- Apps and features you do not use can be turned off: CC Switch stops reading and writing a disabled app's configuration and keeps its existing data
- GitHub Copilot CLI providers, Open Terminal, MCP, Skills, the instructions file, sessions, and usage import: official-account cards only open a terminal, with tokens passed to the terminal process only through environment variables; bring-your-own-model cards are written into Copilot's own `providers.json` when added, so Copilot can select them directly
- Full-text search of session content (off by default; the index lives in the server's Web data directory)
- Privacy filter (off by default): in Routing and Aggregation modes, personal data and secrets in requests are replaced with placeholders before forwarding
- Official subscription quota display for Claude, Codex, and Gemini
- Managed ChatGPT (Codex OAuth) account center, Claude preset, and quota display
- Built-in WebSearch for Claude-to-Codex routing and Alpha Search passthrough for Codex routes
- Environment variable conflict detection and cleanup entry points
- Deep link import via `?deeplink=...` or manual `ccswitch://...` input
- About page entry to open the latest GitHub release page
- Workspace-style UI for Provider, Settings, Skills, and Sessions pages

See [Pi Native Contract and Implementation Boundaries](docs/pi-native-contract-zh.md) and the other Pi documents in the same directory for configuration ownership, synchronization, model capabilities, and UI constraints.

### Quick Start

#### Option 1: Prebuilt Release

1. Open [GitHub Releases](https://github.com/zuoliangyu/cc-switch-web/releases/latest) and download the latest prebuilt package for your system:

   | System | Download |
   | --- | --- |
   | Windows x64 | `cc-switch-web-windows-x64.zip` |
   | macOS (Intel / Apple Silicon) | `cc-switch-web-macos-universal.zip` |
   | Linux x64 | `cc-switch-web-linux-x64.tar.gz` |
   | Linux ARM64 | `cc-switch-web-linux-arm64.tar.gz` |

2. Extract the archive, enter the directory containing the binary, and run it directly:

   ```powershell
   # Windows
   .\cc-switch-web.exe
   ```

   ```bash
   # Linux/macOS
   chmod +x ./cc-switch-web
   ./cc-switch-web
   ```

   In release mode the frontend static assets and Web API share the same port, with `8890` as the default preferred port. If the port is occupied or denied, the service automatically scans forward and prints the actual port it bound to.

3. Open the address printed in the terminal in your browser. For Docker, systemd, or source builds, see "Development" below.

   On Windows and macOS, the package shows a CC Switch tray icon in the notification area / menu bar after startup. Its menu lists each app's providers so you can switch directly (following the current mode: direct, route, failover, aggregation, or additive) and shows the current provider's quota and any problems that need attention; it also has "Open CC Switch in Browser" and "Quit" (quitting first detaches the clients CC Switch took over and then shuts down the service, the same as pressing Ctrl+C in the terminal); on Windows, a left click on the icon also opens the browser. When you start `cc-switch-web.exe` on Windows by double-clicking it, no console window is kept, and logs go to `logs/cc-switch-web.log` in the data directory; when you run it from an open terminal, logs are printed there as before. To run without the tray, pass `--no-tray` or set the environment variable `CC_SWITCH_WEB_TRAY=0`. The Linux packages and the Docker image do not include the tray.

4. Data location: in local Web service mode, Web data is stored in its own directory:

   ```text
   ~/.cc-switch-web
   ```

   This includes `settings.json`, `cc-switch.db`, backup data, and unified Skills storage. On first startup, if this directory does not exist and `~/.cc-switch/cc-switch.db` is found, it is migrated read-only; the source database is never modified by Web. If no CC Switch database is found, migration is skipped and a fresh Web data store is initialized. Legacy `config.json` is not part of the active Web runtime data path. The database runs in WAL mode, so `cc-switch.db-wal` and `cc-switch.db-shm` sit next to it while the service is running. When you back up or move the data directory by hand (including the Docker volume), stop the service or container first, or copy those two files along with it; otherwise recent changes may be lost. In-app backup, export, and WebDAV sync are not affected.

#### Option 2: Docker

```bash
docker pull ghcr.io/zuoliangyu/cc-switch-web:latest
docker run -d --name cc-switch-web \
  -p 127.0.0.1:8890:8890 \
  -v cc-switch-web-data:/data \
  --restart unless-stopped \
  ghcr.io/zuoliangyu/cc-switch-web:latest
```

Open [http://localhost:8890](http://localhost:8890). Web data persists in the `cc-switch-web-data` volume; a new volume initializes a fresh Web data store. The current GHCR runtime image supports `linux/amd64` only; use the Release package on ARM64. By default, the container manages only data inside that volume. To migrate CC Switch data, manage host CLI configuration, or deploy on a LAN/public network, see "Docker", "Access Key", and "Linux systemd Example" below.

## Version

The current version is **`3.9.0`**. This update covers upstream v4.0.65, v4.0.66 and the provider proxy change in `ccd2bb8d6`. It adapts 91 commits for the Web app and skips 15 that do not apply.

- Open Usage → Usage settings → Export to download an Excel report or a CSV of request logs. Add missing prices directly from request details.
- Open Settings → Data → Privacy Filter to add keywords or regular expressions. Preview the redacted text before saving.
- The Apps page groups CLI and desktop installations. “Hide only” keeps syncing. “Disabled” stops configuration access and usage imports. On Windows, local users can resume sessions in their preferred terminal.

**Upgrade notes**

- Loopback requests connect directly. Other requests use the global proxy first, then the third-party provider’s proxy, then the system settings. Official accounts ignore provider proxies.
- Grok Build Desktop supports accounts, MCP and plugins. Writing third-party keys and tracking usage are both off by default. Enabling key integration routes requests through the vendor’s servers. Enabling tracking changes `~/.cursor/hooks.json` on the server.
- The database schema remains at v30. If database corruption prevents startup, stop the service, check the backup date and run `cc-switch-web --restore-damaged-db <backup-filename>`.

Windows and Docker checks passed. The Linux x64 image passed its health check. The ARM64 package was cross-compiled and inspected but has not been run on ARM64 hardware. See the [CHANGELOG](CHANGELOG.md) and [migration log](docs-dev/web-parity-post-a26b7be87-2026-12.md).

Version `3.8.0` completes the Web migration of upstream `b0950d3d..a26b7be87` (v4.0.51–v4.0.64): of 443 commits, 350 are ported, 6 already existed in Web, and 87 are inapplicable. It adds the Step Code app and the WorkBuddy international edition; apps and features you do not use can be turned off; each official account gets its own card; the Apps page lets you choose an install channel and manage each copy when an app is installed in several places; the Codex / Claude / Antigravity desktop apps can be restarted in one click when the page is opened on the local machine; and Codex Fast and long-context requests are priced at their actual tier, so the related past costs are recalculated. The Web API now checks where requests come from: **deployments reached through another domain or a reverse proxy without an access key must set `CC_SWITCH_WEB_ACCESS_KEY` or `CC_SWITCH_WEB_ALLOWED_ORIGINS` after upgrading**. The database schema moves to v30 (migrated automatically on startup). See the [migration ledger](docs-dev/web-parity-post-b0950d3d-2026-12.md) for dispositions and validation, and the [CHANGELOG](CHANGELOG.md) for all changes and upgrade notes.

Version `3.7.0`: the system tray in the Windows and macOS packages now covers the rest of the upstream tray — switching providers per app, quota display, problem notices, and support for third-party tray hosts (since 3.6.0: open in the browser; quitting shuts the service down gracefully; double-clicking on Windows no longer keeps a console window), while the Linux packages and the Docker image are unchanged — see the [tray design](docs-dev/web-tray-design-2026-12.md). Version `3.5.0` completes the Web migration of upstream `5eeac32c..b0950d3d` (v4.0.45–v4.0.50): of 200 commits, 146 are ported, 6 are partially ported (tray parts or intentional Web differences), 2 already existed in Web, and 46 are inapplicable (tray, windows, WebKitGTK, upstream README / manual / CI, tracking short links, and so on). It adds the Qoder CLI app (international and China editions); Antigravity now switches providers through the Enterprise Gateway block in `config.json`, with new route and aggregation modes, Gemini 4 thinking levels and presets, and account sign-in that can be completed in the browser (`acp --login`); it adds an onboarding tutorial, flat tabs on the Skills page, optional client-side encryption for WebDAV sync, and custom config directories for the remaining apps. The database schema moves to v29 (migrated automatically on startup). Validation: on Windows, 3987 frontend tests and 4823 Rust tests pass; on Linux (strict Docker mode), 3987 frontend tests and 4899 Rust tests pass and the release image smoke test passes; zero compiler warnings. See the [migration ledger](docs-dev/web-parity-post-5eeac32c-2026-12.md) for dispositions and validation, and the [CHANGELOG](CHANGELOG.md) for all changes and upgrade notes.

The previous version, `3.2.0`, completed the Web migration of upstream `a3eafa40..5e9812e0` (v4.0.26–v4.0.28 and later): of 108 commits, 80 were ported, 4 partially ported, and 24 inapplicable. It added GitHub Copilot CLI, full-text session search, and server event push, and moved the database to schema v23. See the [migration ledger](docs-dev/web-parity-post-a3eafa40-2026-11.md) for dispositions and validation.

The earlier version `3.1.0` completed the Web migration of upstream `a189980f..a3eafa40` (v4.0.1–v4.0.25): of 758 commits, 560 were ported or adapted, 17 partially ported, and 181 inapplicable (revised to 563 / 15 / 180 after 3.2.0 filled in the underlying frameworks). It added Kimi Code, Antigravity, Oh My Pi, and DeepSeek Harness; converged the UI on upstream's final layout while keeping the Web theme; and brought currency conversion with automatic exchange rates, global filters, success rate / speed / first-token time, and the sidebar Today figure to the usage page. See the [migration ledger](docs-dev/web-parity-post-a189980f-2026-11.md) for dispositions and validation.

The earlier version `3.0.0` was a major update that introduced key-field configuration writes and conflict resolution, Direct/Routing/Aggregation modes, global navigation and an account center, plus structured session reading, usage analysis, and resource management, and completed the applicable Web migration from upstream `f8788719..a189980f` (v4.0.0). Of 195 commits, 176 are ported or adapted for Web and 19 are inapplicable desktop, release, documentation-layout, or Web-specific differences. See the [migration ledger](docs-dev/web-parity-post-f8788719-2026-10.md) for dispositions and validation.

`3.0.0` upgrade notes: legacy shared configuration snippets are no longer merged or copied back wholesale. New requests no longer apply cost multipliers; historical amounts retain their original basis. Provider and preset lists use A–Z name order, with manual ranking and commercial identity badges removed. Failover queues retain their execution priority.

Windows validation: 1385 frontend tests passed with 2 existing skips; 2480 Rust tests passed with 5 existing ignored tests. TypeScript and Rust checks for all targets passed, with zero Rust compiler warnings. Release builds, Docker, Linux/macOS compilation, and real-account integration were not run in this cycle.

The global sidebar opens MCP, Skills, Prompts, universal providers, Sessions, Usage, Accounts, Apps, and Settings. Expansion overlays content without reflow; mobile uses a drawer. Accounts groups Copilot, ChatGPT, and xAI accounts, quotas, and provider references, listing affected providers before removal. Managed ChatGPT models can be fetched directly; Copilot Enterprise domain sign-in remains unsupported. Hermes keeps separate drafts for its two memory files. See [global pages and resources](docs/web-global-resources-guide-zh.md) (Chinese) for operations and APIs.

Claude Code, Codex, Gemini, and Grok Build use key-field writes and three-way conflict editing. Switching preserves global settings; saved global edits apply immediately. Legacy shared snippets are no longer merged or copied back wholesale. Codex commits config, login stash, model catalog, and account marker together. Gemini commits both files without changing OAuth files; Grok removes old model tables using write records. Claude Desktop modifies gateway fields in its own profile. State and first-write backups live in the Web data directory (default `~/.cc-switch-web`). Initial JSON writes may normalize whitespace and escaping; TOML/dotenv retain unchanged formatting and comments.

The browser supports Direct, Routing, and Claude/Codex Aggregation. Direct selection and the proxy default are independent. Normal shutdown restores direct client access and startup restores the saved mode. Official Codex routes preserve the session-history bucket, support compaction replay, bounded state retries, and catalog refresh. Switching Gemini prompts a client restart. See the [routing guide](docs/claude-codex-routing-guide-zh.md) (Chinese).

Usage includes heatmaps, 20-row pagination, exact/estimated output speed, and the last scan time. Quotas show remaining amounts, reset countdowns, refresh feedback, and saved ChatGPT resets with expiry dates. New requests ignore cost multipliers; historical billing retains its original basis. models.dev price sync defaults on and respects a saved off setting.

The MCP editor supports structured fields, masked secrets, and multi-server paste. MCP/Skills bulk toggles affect filtered results only and offer undo; resync reports each app's outcome. Skills reports repository failures and skipped ZIP entries, distinguishes automatic/symlink/copy modes, and virtualizes large lists. Prompts can be copied as separate disabled records in other apps.

Apps manages installation/upgrades for nine CLIs, installation-source conflicts, and tasks across page changes. Operations affect the service host. Sessions supports nine sources with structured turns, tools, diffs, on-demand images/output, full-text search, Markdown downloads, and token/cost summaries. Paths shown in the browser belong to the service host.

Presets include 88API, Tu-zi, and Command Code, with GPT-6.1 Sol pricing. MiniMax Code accepts custom identifiers and rejects collisions; Pi provides structured model editing and capability completion. Model metadata matches presets and models.dev by API address and fills empty fields only. OpenCode JSONC editing preserves comments and unknown fields and detects external changes.

This repository treats `0.1.0` as its initial Web release baseline; previous inherited release history has been removed and should be considered part of the upstream project history.

## Relationship to Upstream

- Upstream project: [cc-switch](https://github.com/farion1231/cc-switch)
- Current Web repository: [zuoliangyu/cc-switch-web](https://github.com/zuoliangyu/cc-switch-web)
- Author: 左岚 ([Bilibili](https://space.bilibili.com/27619688))
- This repository focuses on the Web branch direction of CC Switch
- If you are looking for the original CC Switch project or upstream release information, please visit the upstream repository directly
- When project positioning or external description changes, all language README files in this repository should be updated together

## Development

### Quick Commands

| Scenario | Command |
| --- | --- |
| Interactive menu (wraps the commands below) | `.\menu.ps1` / `./menu.sh` |
| Local development (`w`) | `pnpm dev` |
| Docker foreground development (`d`) | `pnpm dev -- d` |
| Local release build (`w`) | `pnpm build` |
| Docker image build (`d`) | `pnpm build -- d` |
| Project check | `.\scripts\check.ps1` |
| Local CI check | `.\scripts\ci-check.ps1` |
| Export artifacts on Windows | `.\scripts\package-artifacts.ps1` |
| Docker full verification (checks/tests + Linux packages + image smoke) | `pnpm verify:docker` |

Script entry layout:

- `scripts/*.mjs` contains the cross-platform main logic used directly by `pnpm` and CI
- `scripts/*.ps1` provides thin Windows-local wrappers for PowerShell usage
- `scripts/lib/process.mjs` and `scripts/lib/entry.ps1` hold the shared Node / PowerShell execution helpers to avoid duplicated scripting logic
- The root `menu.ps1` / `menu.sh` present the common commands as a numbered menu; pass a number to run one directly, e.g. `./menu.sh 8`
- `pnpm verify:docker` copies the sources into a container (no host bind mount) and, with the same Rust 1.96 / Node 20 as CI, runs in strict mode (warnings are errors) `pnpm check`, `vite build`, vitest, `cargo check` (native Linux + Windows cross-check), and `cargo test`, then Linux x64/arm64 packaging and an image `/api/health` smoke check; run only `verify`, `package`, or `smoke` if needed

### Local Development

1. Install dependencies:

   ```bash
   pnpm install --frozen-lockfile
   ```

   Rust `1.96+` is required for the backend build and check steps.

2. Start development mode:

   ```bash
   pnpm dev
   ```

   Equivalent explicit form:

   ```bash
   pnpm dev -- w
   ```

   On Windows, you can also run:

   ```powershell
   .\scripts\dev.ps1 w
   ```

   To pin ports explicitly, you can run:

   ```bash
   pnpm dev -- --frontend-port 3300 --backend-port 8890
   pnpm dev -- w -f 3300 -b 8890 --host 127.0.0.1
   ```

   On Windows:

   ```powershell
   .\scripts\dev.ps1 w -f 3300 -b 8890
   ```

3. Open [http://localhost:3000](http://localhost:3000). The frontend connects to the local Rust service at `http://127.0.0.1:8890`.
   In local development, open the frontend dev URL instead of the backend port. `pnpm dev` disables backend static frontend hosting by default, and when a preferred port is unavailable it automatically scans forward and wires the final backend address into Vite.

4. `pnpm dev` enables local request debug logs by default:
   - Browser DevTools show frontend request/response logs
   - The Rust service terminal shows Web API method/path/status/duration logs
   - You can override this with `VITE_RUNTIME_DEBUG_REQUESTS=0|1` and `CC_SWITCH_WEB_DEBUG_API=0|1`

### Build a Release Binary from Source

1. Build the embedded release binary:

   ```bash
   pnpm build
   ```

   Equivalent explicit form:

   ```bash
   pnpm build -- w
   ```

   On Windows, you can also run:

   ```powershell
   .\scripts\build.ps1 w
   ```

2. Output path:

   - Windows: `backend\target\release\cc-switch-web.exe`
   - Linux/macOS: `backend/target/release/cc-switch-web`

3. Run the binary directly, then open the final address printed in the terminal. The frontend static assets and Web API share the same service port. The default preferred port is `8890`:

   ```bash
   ./backend/target/release/cc-switch-web --backend-port 8890
   ```

   Windows:

   ```powershell
   .\backend\target\release\cc-switch-web.exe -b 8890
   ```

   If the preferred port is already in use, excluded by the OS, or denied by local policy, the service automatically scans forward and prints the actual port it bound to.

4. In local Web service mode, CC Switch Web stores its own data in a separate directory:

   ```text
   ~/.cc-switch-web
   ```

   This includes files such as `settings.json`, `cc-switch.db`, backup data, and unified Skills storage. On first startup, if this directory does not exist, data is migrated read-only from `~/.cc-switch`. Settings → Data also provides a manual re-migration action that backs up Web data first. Web never modifies the CC Switch source database. Legacy `config.json` is not part of the active Web runtime data path. The database runs in WAL mode, so `cc-switch.db-wal` and `cc-switch.db-shm` sit next to it while the service is running. When you back up or move the data directory by hand (including the Docker volume), stop the service or container first, or copy those two files along with it; otherwise recent changes may be lost. In-app backup, export, and WebDAV sync are not affected.

### Access Key (Optional)

Set `CC_SWITCH_WEB_ACCESS_KEY` to protect the Web API. The key must contain at least 16 characters. Leaving it unset or empty preserves the existing unauthenticated mode.

```bash
CC_SWITCH_WEB_ACCESS_KEY='replace-with-a-long-random-key' ./backend/target/release/cc-switch-web
```

PowerShell:

```powershell
$env:CC_SWITCH_WEB_ACCESS_KEY='replace-with-a-long-random-key'; .\backend\target\release\cc-switch-web.exe
```

After verification, the browser stores the key only in the current tab's `sessionStorage`. LAN or Internet deployments should still use an HTTPS reverse proxy: the access key provides authentication, not transport encryption.

Without an access key, the server only accepts requests from CC Switch's own pages and from command-line tools, so other web pages you have open cannot call the API. No setup is needed when you use `localhost`, an IP address, a host name without dots, or a domain ending in `.local`, `.lan`, `.internal`, or `.home.arpa`. For any other domain (for example behind a reverse proxy), set an access key or list the address in `CC_SWITCH_WEB_ALLOWED_ORIGINS`, separating multiple entries with commas:

```bash
CC_SWITCH_WEB_ALLOWED_ORIGINS='https://cc.example.com' ./backend/target/release/cc-switch-web
```

If the frontend is served from a different address than the API, list the page's address in this variable whether or not an access key is set.

### Docker

The release workflow publishes the `linux/amd64` runtime image to GitHub Container Registry:

```bash
docker pull ghcr.io/zuoliangyu/cc-switch-web:latest
docker run -d --name cc-switch-web \
  -p 8890:8890 \
  -e CC_SWITCH_WEB_ACCESS_KEY='replace-with-a-long-random-key' \
  -v cc-switch-web-data:/data \
  ghcr.io/zuoliangyu/cc-switch-web:latest
```

Version tags also publish matching `vX.Y.Z`, `X.Y.Z`, and `X.Y` image tags. The Registry runtime image currently targets `linux/amd64`; arm64 remains available as the standalone static binary package described below.

1. Build the Docker image:

   ```bash
   pnpm build -- d
   ```

   On Windows, you can also run:

   ```powershell
   .\scripts\build.ps1 d
   ```

2. Run the Docker stack in the foreground:

   ```bash
   pnpm dev -- d
   ```

   On Windows, you can also run:

   ```powershell
   .\scripts\dev.ps1 d
   ```

   To override the exposed service port:

   ```bash
   CC_SWITCH_WEB_PORT=8895 pnpm dev -- d
   ```

   PowerShell:

   ```powershell
   $env:CC_SWITCH_WEB_PORT=8895; .\scripts\dev.ps1 d
   ```

3. If you want background mode after the image is built, use Docker directly:

   ```bash
   docker compose up -d
   docker compose logs -f
   docker compose down
   ```

   To enable the access key with Compose:

   ```bash
   CC_SWITCH_WEB_ACCESS_KEY='replace-with-a-long-random-key' docker compose up -d
   ```

4. Open [http://localhost:8890](http://localhost:8890) or your overridden port. The container serves the embedded frontend and API on the same port. Docker mode keeps `CC_SWITCH_WEB_PORT_SCAN_COUNT=1` by default so that published port mappings stay stable. Persistent data is stored in the `cc-switch-web-data` volume. The Plugins page manages plugins through each app's official CLI, which must be installed on the machine that runs the CC Switch Web service; the official image does not include these CLIs, so in a container deployment the Plugins page shows them as not installed. If you need it, build your own image with the CLIs installed, or run the Release package directly on the host.

5. If you want the containerized service to manage host-side CLI config directories directly, first copy the example file:

   ```bash
   cp docker-compose.host.example.yml docker-compose.host.yml
   ```

   Then adjust the paths for your machine and run:

   ```bash
   docker compose -f docker-compose.yml -f docker-compose.host.yml up -d
   ```

   The example file is primarily for Linux servers and uses `$HOME` paths for `.claude`, `.codex`, `.gemini`, `.config/opencode`, and `.config/openclaw`. To enable automatic or manual CC Switch migration, uncomment `${HOME}/.cc-switch:/data/.cc-switch:ro`; the migration source remains read-only inside the container.

### Export Linux Package Inside Docker

If you want a Linux release package without polluting the host build environment, use Docker Buildx directly:

```bash
docker buildx build --target package-linux-tar --output type=local,dest=release/docker-linux .
```

Exported archive:

```text
release/docker-linux/cc-switch-web-linux-x64.tar.gz
```

If you want the unpacked directory instead:

```bash
docker buildx build --target package-linux-dir --output type=local,dest=release/docker-linux .
```

Exported directory:

```text
release/docker-linux/cc-switch-web-linux-x64/
```

The package contains the single executable `cc-switch-web`. After extracting on Linux, run that binary directly.

#### ARM / Embedded Boards

For 64-bit ARM boards (aarch64 / arm64, such as Raspberry Pi 3/4/5 on a 64-bit OS,
RK35xx, and various Allwinner boards), use the separate `Dockerfile.arm64`
(`messense/rust-musl-cross` cross-compiles on an amd64 host without QEMU, finishes in
a few minutes, and needs no binfmt). Do not pass `--platform`:

```bash
docker buildx build -f Dockerfile.arm64 --target package-linux-tar   --output type=local,dest=release/docker-linux .
# -> release/docker-linux/cc-switch-web-linux-arm64.tar.gz
```

The Web Package release workflow triggered by a `v*` tag produces both
`linux-x64` and `linux-arm64` `tar.gz` packages automatically.

> 32-bit armv7 is not provided yet: the direct dependency `rquickjs-sys` ships no
> prebuilt FFI bindings for `armv7-unknown-linux-musleabihf`, and cross-compiling
> needs an extra bindgen/libclang toolchain that is not in the release matrix.

The exported Linux binaries are all statically linked (musl): x64 is
`x86_64-unknown-linux-musl` and arm64 is `aarch64-unknown-linux-musl`, which
reduces problems caused by differences in host runtime libraries.

### Export Artifacts On Windows

If you are working on Windows and already have Rust plus Docker/Buildx installed locally, run:

```powershell
.\scripts\package-artifacts.ps1
```

If you only want the project static checks on Windows, use:

```powershell
.\scripts\check.ps1
```

It only runs the existing Node script validation, TypeScript check, and Rust check. It does not trigger any Docker build.

If you want to reproduce the full CI check flow locally on Windows, use:

```powershell
.\scripts\ci-check.ps1
```

That runs the static checks first, then the same Docker smoke check used in CI: `docker build` + container startup + `GET /api/health`. If port `8890` is already occupied, override it with:

```powershell
.\scripts\ci-check.ps1 -DockerSmokePort 8895
```

If you prefer the npm script for static checks, you can still run:

```powershell
pnpm check
```

The Windows export script now directly produces the local release-equivalent artifact set:

- Windows executable: `release\local-artifacts\windows\cc-switch-web.exe`
- Linux release package: `release\local-artifacts\linux\cc-switch-web-linux-x64.tar.gz`
- Docker image archive: `release\local-artifacts\docker\cc-switch-web-docker-image.tar.gz`

Details:

- The Windows artifact comes from local `cargo build --locked --release`
- The Linux artifact comes from Docker Buildx using the `package-linux-tar` stage
- The Docker image archive can be imported with:

```powershell
docker load -i .\release\local-artifacts\docker\cc-switch-web-docker-image.tar.gz
```

### Linux systemd Example

If you want to keep the service running on a headless Linux server, use:

`deploy/systemd/cc-switch-web.service.example`

Recommended steps:

1. Build the release binary on Linux, or copy a packaged Linux artifact into `/opt/cc-switch-web`.

2. Copy the service file into the system directory:

   ```bash
   sudo cp deploy/systemd/cc-switch-web.service.example /etc/systemd/system/cc-switch-web.service
   ```

3. Adjust these fields for your machine:
   - `User`
   - `Group`
   - `WorkingDirectory`
   - `HOME`
   - `ExecStart`

4. Reload and start:

   ```bash
   sudo systemctl daemon-reload
   sudo systemctl enable --now cc-switch-web
   ```

5. Check status and logs:

   ```bash
   sudo systemctl status cc-switch-web
   sudo journalctl -u cc-switch-web -f
   ```

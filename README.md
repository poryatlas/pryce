<p align="center">
  <img src="assets/icon.svg" width="72" height="72" alt="Pryce">
</p>

<h1 align="center">Pryce</h1>

<p align="center">
  <strong>A minimalist configuration and asset hub for personal AI developer environments.</strong>
</p>

<p align="center">
  <strong>English</strong> · <a href="README.zh-CN.md">简体中文</a>
</p>

<p align="center">
  <a href="docs/DESIGN.md">Design</a> ·
  <a href="docs/ROADMAP.md">Roadmap</a> ·
  <a href="docs/CONFIG.md">Configuration</a> ·
  <a href="docs/T3_CODE.md">T3 Code</a> ·
  <a href="docs/LESSONS_AND_HARVEST.md">Lessons &amp; Harvest</a> ·
  <a href="docs/ART.md">Artwork</a> ·
  <a href="docs/credits.md">Credits</a> ·
  <a href="CONTRIBUTING.md">Contributing</a> ·
  <a href="SECURITY.md">Security</a>
</p>

<p align="center">
  <img src="assets/banners/pryce.png" width="100%" alt="Pryce · Prussian-indigo woodblock silhouette of wheelchair-bound Pryce animating three translucent ice sculptures (older sister Blue and younger brother Silver chasing an ice Delibird) beside a frost-colored Swinub">
</p>

> **M1.5 on `main` (`0.1.0-dev`)** — Linux and WSL2 Pi Profiles include read-only listing, diagnostics, JSON reports and single-Profile recovery. Merged via [PR #1](https://github.com/poryatlas/pryce/pull/1), the baseline passed remote Linux CI (216 tests, formatting, strict Clippy and the P0 line limit), 14 separate fault-injection checks, and isolated WSL2 x86_64 runs covering Pi, T3 Code, live npm installation, HTTPS CONNECT proxying, PATH shadowing and a live OpenAI cloud smoke test. Native non-WSL2 Linux and ARM64 runtime execution remain tracked separately. [M1.5 verification record](docs/ROADMAP.md#m15--diagnose-recover-and-release).
>
> M1.4 WSL2 x86_64 checks covered the binary-only Starter, project assets and native MCP through Pi RPC, and a separate T3 Code loopback RPC session. A two-round synthetic settings audit exercised the read-only guidance. [M1.4 verification record](docs/ROADMAP.md#m14--load-assets-and-check-t3-code-settings).
>
> M1.3 WSL2 x86_64 checks covered installation from the official npm registry through a configured proxy, a synthetic Pi model request through a named loopback HTTP proxy, concurrent direct Pi RPC and a separate T3 Code loopback RPC run. Native Linux, ARM64 execution, remote CI, external cloud model traffic and HTTPS CONNECT for Pi model traffic were outside the verified M1.3 results. [M1.3 verification record](docs/ROADMAP.md#m13--handle-network-setup-and-installation).
>
> In M1.2 on WSL2 x86_64, two projects made parallel direct Pi RPC requests with different initial models. A separate T3 Code run discovered the managed model and received the expected streaming reply in a fresh Pi RPC session. Both runs used loopback endpoints and synthetic credentials. [M1.2 verification record](docs/ROADMAP.md#m12--isolate-accounts-and-concurrent-projects).

Pryce publishes a named launcher for the same **Profile** from a terminal or T3 Code. Each Profile, such as `pi-work`, gives Pi its own directory for native login, preferences and sessions.

## Try the development build

On Linux or WSL2, use Git and stable Rust with Cargo (edition 2024). Profile management and launch require a usable `/proc`. No tagged release yet.

```sh
git clone https://github.com/poryatlas/pryce.git
cd pryce
cargo run --locked -- --version
cargo run --locked -- --help
cargo test --locked
```

The version is `pryce 0.1.0-dev`. Bare `pryce` and `pryce show` list Profiles without writes.

## Launch your first Pi Profile

Build Pryce and choose an existing Pi or a fresh install. The walkthrough uses a temporary HOME and fresh config for a smoke test. Use your usual HOME and persistent directories for daily use and login. [First Profile walkthrough](docs/CONFIG.md#start-with-one-native-profile).

`init pi-work --host pi --no-input` fills in missing configuration files. `show pi-work` reports configuration, publication, readiness and recovery separately, with remedies for blockers. `apply pi-work --dry-run` previews publication without writes, and `apply pi-work` publishes the launcher. Management commands accept `--config-dir <path>` before or after the subcommand. [Path overrides and Pi lookup](docs/CONFIG.md#m11-configuration-and-recovery).

For native login, use the verified login command from named `show` when available, then enter `/login` in Pi. For scripts, add `--json` to any management command or listing. Stdout contains one versioned object even on failure, with empty stderr. Reports omit credential and environment values and can include local paths. [Login and JSON reports](docs/CONFIG.md#inspect-a-profile-and-sign-in).

Relative paths in `--config-dir`, `PRYCE_CONFIG_DIR` and `PRYCE_DATA_DIR` start from the management command's working directory. In `config.local.toml`, relative `data_dir`, `tools_dir`, `bin_dir` and `[hosts.pi] executable` paths start from the config directory. `~` expands using `HOME` in either case.

Use real directory components for configuration and Pryce-managed directories. The external Pi executable entry may be a symlink.

Leave model selection to Pi to keep its native defaults, or select a published model using native login or an explicit credential reference. Register project model choices with `pryce apply pi-work --project .` at each project root. The closest registration uses an enabled model on the Profile's default account. [Six-layer configuration and project walkthrough](docs/CONFIG.md#m12-layered-configuration).

## Install Pi or select a proxy

Run `pryce apply pi-work --install` to install a missing default Pi through an isolated npm prefix. Have `node` and `npm` on `PATH` (Node.js 22.19+ for Pi 1.12.0). Pryce reports installation or reuse separately from publication and subsequent cleanup. Fix an invalid executable override. If `<tools_dir>/pi/current` is broken, repair it or move it aside before retrying. Check readiness with `pryce show pi-work` and run the reported launcher with `--version`. [Installation steps](docs/CONFIG.md#install-pi-with-pryce).

For a fresh install, keep `<tools_dir>/pi` outside the `roots`, `compiled` and `profiles` trees under `data_dir`, including the project `overlay.json` paths. `bin_dir = "<tools_dir>/pi"` is valid for a non-conflicting launcher such as `pi-work`, a sibling of `current`. Pryce rechecks configuration and publication under the Profile lock and the target under the tool lock. To resolve a reported conflict, adjust `tools_dir` or `bin_dir` and rerun `apply pi-work --install --dry-run`.

By default, Pi inherits proxy settings from its caller. Use `off` to clear them or configure a named HTTP proxy. A local project can select a defined proxy or `off`. `PRYCE_PROXY=off pi-work --version` overrides the choice for one launch when the launcher is on `PATH`. npm uses the global proxy policy. Exhausting the one-second budget prevents direct fallback for launch or installation. Named `show` can check the effective proxy's static TCP reachability even when Pi or credentials are unavailable, provided the Profile and project checks pass. Listing and previews skip probes. TCP reachability alone cannot verify provider traffic. [Proxy example](docs/CONFIG.md#choose-a-proxy).

## Add Starter assets

```sh
pryce init pi-work --host pi --no-input --starter
pryce apply pi-work --dry-run
pryce apply pi-work
```

Configure a usable Pi before applying. Starter copies two Skills and the T3 Code Playbook from the binary and selects them only when it creates `config.toml`. Rerunning fills in missing files and keeps edits and selections. With an existing config, merge the suggested `[common]` entries yourself. Setting up Starter assets requires neither a source checkout nor a download. Projects may choose a subset of the Profile's enabled Skills, Prompts and Rules. Pi manages its own MCP servers and project trust. [Starter setup and asset selection](docs/CONFIG.md#start-with-the-offline-starter).

## Check T3 Code provider settings

Use the published Starter Skills or supply the [T3 Code Playbook](library/playbooks/orchestrators/t3-code.md) and the two Markdown Skills directly. [`env-audit`](library/skills/env-audit/SKILL.md) compares launcher paths, shared variables and proxy settings across selected instances. [`configure-env`](library/skills/configure-env/SKILL.md) groups common fixes and lists individual exceptions. Edit the settings in T3 Code and ask for a recheck. Both Skills are for read-only checks and manual guidance. [Two-round synthetic check](docs/T3_CODE.md#one-check-across-multiple-instances).

For managed Pi, use the absolute `pi-work` launcher path on the T3 server. The launcher reads published settings without shell initialization. Node, inherited proxy variables and any explicit credential source variable must be available to the provider process when needed. Pryce leaves T3 settings under your control. [Launcher setup and multi-provider audit](docs/T3_CODE.md).

## Clean and recover

- When `show` reports an eligible undo or interrupted apply, preview with `pryce apply pi-work --restore --dry-run`, then run the same command without `--dry-run`. A voluntary undo is single-use. An interrupted clean or unregistration resumes with the original clean command. If a required v2 snapshot is missing or replaced, preserve state and follow the reported remedy rather than running `clean`. Older interrupted v1 records without recovery intent use clean and republish. [Recovery steps and v1 compatibility](docs/CONFIG.md#recover-and-republish).
- Preview removal with `pryce clean pi-work --dry-run`. Clean with the original registration before moving published paths. If all managed outputs are verified absent, full clean can still reset a trusted publication so it can be applied again. Full clean withdraws recovery eligibility and preserves tools, configuration and native `roots/` with logins and sessions. `clean --project .` unregisters the exact root and invalidates a snapshot containing it. Preserve conflicting replacements and follow the reported remedy. [Cleanup and recovery](docs/CONFIG.md#recover-and-republish) · [Project recovery](docs/CONFIG.md#check-what-will-actually-run).
- If `apply` reports that the new Profile is active but expired asset cleanup failed, move the reported conflicting entry aside and retry the same `apply`. `show` reports pending cleanup. The retry keeps the current publication when inputs are unchanged. [Asset capacity and cleanup](docs/CONFIG.md#asset-capacity-and-cleanup).

## Planned scope

Rust adapters are limited to `pi`, `omp` and `dsh`, with four management commands. M1.5 has a 7,750-line production Rust ceiling with review at 6,200 lines. Review reductions before M2 to make room for more hosts and platforms. P0 has a 7,000-line target and an 8,000-line hard ceiling. Optional observation is a later milestone with its own budget. [Production budget](docs/DESIGN.md#production-budget).

## Documents

- [Design](docs/DESIGN.md) and [Roadmap](docs/ROADMAP.md) — Linux/WSL2 Pi first, then OMP and DSH, optional observation, native macOS/Windows parity and stable distribution.
- [Skill and Playbook authoring guide](docs/SKILLS.md) — Write one Playbook per tool and reuse both Skills for read-only checks, setup guidance and rechecks. T3 Code is the reference example. Codex CLI, Claude Code and AGY are planned for M2.
- [Lessons & Harvest](docs/LESSONS_AND_HARVEST.md) — Scope decisions and regression cases from Sheba and Rotom.
- [Artwork](docs/ART.md) and [Credits](docs/credits.md) — Emblem variants, banner sources and attribution.
- [Contributing](CONTRIBUTING.md) and [Security](SECURITY.md) — Verification, contribution and private reporting.

## License

Pryce code and documentation are available under the [MIT License](LICENSE). See the [artwork credits](docs/credits.md#reuse) for the icons, banner and third-party motifs.

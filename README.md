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

> **M1.3 development build** — Pi Profiles add proxy selection and opt-in Pi installation. WSL2 x86_64 checks covered installation from the official npm registry through a configured proxy, a synthetic Pi model request through a named loopback HTTP proxy, concurrent direct Pi RPC and a separate T3 Code loopback RPC run. Native Linux, ARM64 execution, remote CI, external cloud model traffic and HTTPS CONNECT for Pi model traffic remain unverified for this candidate. [M1.3 verification record](docs/ROADMAP.md#m13--handle-network-setup-and-installation).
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

The version is `pryce 0.1.0-dev`. Bare `pryce` also displays help.

## Launch your first Pi Profile

Build Pryce and choose an existing Pi or a fresh install. The walkthrough uses a temporary HOME and fresh config for a smoke test. Use your usual HOME and persistent directories for daily use and login. [First Profile walkthrough](docs/CONFIG.md#start-with-one-native-profile).

`init pi-work --host pi --no-input` fills in missing configuration files. `show pi-work` reports configuration validity, published state and executable readiness. `apply pi-work --dry-run` previews publication without writes, and `apply pi-work` publishes the launcher. To preview removal, use `clean pi-work --dry-run`. Each command accepts `--config-dir <path>` before or after the subcommand. See [path overrides and Pi lookup](docs/CONFIG.md#m11-configuration-and-recovery).

If publication inspection fails, `show` limits validation to source files, including any requested project. It reports `valid` for verified sources, `invalid` for source errors or `unknown` when evidence is insufficient. Ownership errors take priority. This path skips credential reads and proxy probes and exits nonzero. [Recovery steps](docs/CONFIG.md#recover-and-republish).

Relative paths in `--config-dir`, `PRYCE_CONFIG_DIR` and `PRYCE_DATA_DIR` start from the management command's working directory. In `config.local.toml`, relative `data_dir`, `tools_dir`, `bin_dir` and `[hosts.pi] executable` paths start from the config directory. `~` expands using `HOME` in either case.

Use real directory components for configuration and Pryce-managed directories. The external Pi executable entry may be a symlink.

Leave model selection to Pi to keep its native defaults, or select a published model using native login or an explicit credential reference. Register project model choices with `pryce apply pi-work --project .` at each project root. The closest registration uses an enabled model on the Profile's default account. [Six-layer configuration and project walkthrough](docs/CONFIG.md#m12-layered-configuration).

## Install Pi or select a proxy

Run `pryce apply pi-work --install` to install a missing default Pi through an isolated npm prefix. Have `node` and `npm` on `PATH` (Node.js 22.19+ for Pi 1.12.0). Pryce reuses an existing usable Pi. Fix an invalid executable override. If `<tools_dir>/pi/current` is broken, repair it or move it aside before retrying. After repair, `Profile is already current.` describes the Profile publication. Use `pryce show pi-work` to confirm `Pi: ready` and run the reported launcher with `--version`. `clean` keeps tools and native state. [Installation steps](docs/CONFIG.md#install-pi-with-pryce).

For a fresh install, keep `<tools_dir>/pi` outside the `roots`, `compiled` and `profiles` trees under `data_dir`, including the project `overlay.json` paths. `bin_dir = "<tools_dir>/pi"` is valid for a non-conflicting launcher such as `pi-work`, a sibling of `current`. Pryce rechecks configuration and publication under the Profile lock and the target under the tool lock. To resolve a reported conflict, adjust `tools_dir` or `bin_dir` and rerun `apply pi-work --install --dry-run`.

By default, Pi inherits proxy settings from its caller. Use `off` to clear them or configure a named HTTP proxy. A local project can select a defined proxy or `off`. `PRYCE_PROXY=off pi-work --version` overrides the choice for one launch when the launcher is on `PATH`. npm uses the global proxy policy. Exhausting the one-second proxy resolution budget returns an error and prevents direct fallback for launch or installation. `show` can check static TCP reachability, and dry runs skip all probes and installation. TCP reachability alone cannot verify provider traffic. [Proxy example](docs/CONFIG.md#choose-a-proxy).

## Check T3 Code provider settings

Use the [T3 Code Playbook](library/playbooks/orchestrators/t3-code.md) with the same two Skills planned for Codex CLI and AGY. [`env-audit`](library/skills/env-audit/SKILL.md) compares launcher paths, shared variables and proxy settings across selected instances. [`configure-env`](library/skills/configure-env/SKILL.md) groups common fixes and lists individual exceptions. Edit the settings in T3 Code and ask for a recheck. Neither Skill writes T3 settings or restarts services.

For managed Pi, use the absolute `pi-work` launcher path on the T3 server. The launcher reads published settings without shell initialization. Node, inherited proxy variables and any explicit credential source variable must be available to the provider process when needed. Pryce leaves T3 settings under your control. [Launcher setup and multi-provider audit](docs/T3_CODE.md).

## Clean and recover

- Reapply config changes at the same paths with `apply`. Before moving published paths, after an interrupted publication, or to repair a missing managed Pi provider row, run Profile-wide `clean` with the original configuration, then apply again. Native roots and ownership survive clean. [Recovery steps](docs/CONFIG.md#recover-and-republish).
- For a missing or stale project overlay, use the apply command printed by the launcher. `clean --project .` unregisters only the exact root and preserves a conflicting overlay and its registration. Profile-wide clean removes other matching outputs and keeps the conflict on record. Move the reported overlay aside and rerun the same clean before republishing. [Project recovery](docs/CONFIG.md#check-what-will-actually-run).

## Planned scope

Assets and starter options are planned for M1.4. M1.5 covers unified `show` diagnostics, installation feedback, JSON output, bare listing and snapshot restore. Rust adapters are limited to `pi`, `omp` and `dsh`, with four management commands. M1.3 uses 4,059 production Rust lines within its temporary 4,150-line allowance. P0 has a 4,000-line target and a 5,000-line hard ceiling. Optional observation is a later milestone. [Production budget](docs/DESIGN.md#production-budget).

## Documents

- [Design](docs/DESIGN.md) and [Roadmap](docs/ROADMAP.md) — Linux/WSL2 Pi first, then OMP and DSH, optional observation, native macOS/Windows parity and stable distribution.
- [Skill and Playbook authoring guide](docs/SKILLS.md) — Write one Playbook per tool and reuse both Skills for read-only checks, setup guidance and rechecks. T3 Code is the reference example. Codex CLI, Claude Code and AGY are planned for M2.
- [Lessons & Harvest](docs/LESSONS_AND_HARVEST.md) — Scope decisions and regression cases from Sheba and Rotom.
- [Artwork](docs/ART.md) and [Credits](docs/credits.md) — Emblem variants, banner sources and attribution.
- [Contributing](CONTRIBUTING.md) and [Security](SECURITY.md) — Verification, contribution and private reporting.

## License

Pryce code and documentation are available under the [MIT License](LICENSE). See the [artwork credits](docs/credits.md#reuse) for the icons, banner and third-party motifs.

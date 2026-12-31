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

> **M1.1 in progress** — The Rust development build shows help and version information. Two Markdown Skills and the T3 Code Playbook are usable today. Profile commands and host launchers are still planned. No release has been published.

Pryce is designed to launch the same agent configuration from a terminal or T3 Code. A **Profile** names one isolated identity, such as `pi-work`. Two projects can share that login while using different supported models and resources.

## Try the development build

On Linux or WSL2, use Git and stable Rust with Cargo (edition 2024). No host installation or credentials are needed.

```sh
git clone https://github.com/poryatlas/pryce.git
cd pryce
cargo run --locked -- --version
cargo run --locked -- --help
cargo test --locked
```

Expect `pryce 0.1.0-dev`, a short usage message and passing CLI tests. Running without arguments also shows help. These checks leave your agent settings untouched.

## What Pryce will manage

- **Profiles** — Compile readable configuration at `apply` time. Use platform-standard directories or set `--config-dir` / `PRYCE_CONFIG_DIR`. Launchers find the compiled configuration without a shell startup file. Host binaries are installed separately.
- **Shared settings** — Maintain Skills, Rules, Prompts and Playbooks in the repository. `init --starter` copies passive resources for offline use. Edit the selection in `config.toml` and keep local exceptions separate.
- **Scope** — Only `pi`, `omp` and `dsh` have Rust host adapters. P0 targets 4,000 production lines with a 5,000-line limit and four commands. Markdown Playbooks and Skills cover surrounding tools. Optional observation can later include read-only Codex and Claude Code usage.

## Planned workflow for M1

```sh
pryce init pi-work --host pi --starter
pryce show pi-work
pryce apply pi-work --dry-run
pryce apply pi-work --install
pi-work
```

On first use, a missing Pi installation is expected until you supply an executable or request `--install`. Bare `pryce` and `show` distinguish invalid inputs, unapplied changes and runtime readiness. From a project root, use `pryce apply pi-work --project .` to register its overrides. See the [configuration examples](docs/CONFIG.md).

## Check T3 Code provider settings

Use the [T3 Code Playbook](library/playbooks/orchestrators/t3-code.md) with the same two Skills planned for Codex CLI and AGY. [`env-audit`](library/skills/env-audit/SKILL.md) compares launcher paths, shared variables and proxy settings across selected instances. [`configure-env`](library/skills/configure-env/SKILL.md) groups common fixes and lists individual exceptions. Edit the settings in T3 Code and ask for a recheck. Neither Skill writes T3 settings or restarts services.

See the [multi-provider example](docs/T3_CODE.md). In M1, a managed Pi instance can use the absolute `pi-work` launcher path on the T3 server and receive shared Profile variables without duplicating them in T3. Independent providers use those values as a reference only.

## Planned safety, backup and recovery

- Preview with `apply --dry-run`. Each Profile keeps one previous managed snapshot in `<data_dir>/compiled/backups/last/<profile>/`. Preview recovery with `pryce apply pi-work --restore --dry-run`, then omit `--dry-run` to restore.
- `clean` removes only matching, tracked launchers and regenerable outputs. Keep native roots, logins, sessions, user preferences, backups and source configuration intact.
- Keep credentials in the native host, a named environment variable or private `0600 secrets.toml`. A conflicting explicit account must fail safely. Never copy secrets across providers. See [Security](SECURITY.md).

## Documents

- [Design](docs/DESIGN.md) and [Roadmap](docs/ROADMAP.md) — Linux/WSL2 Pi first, then OMP and DSH, optional observation, native macOS/Windows parity and stable distribution.
- [Skill and Playbook authoring guide](docs/SKILLS.md) — Write one Playbook per tool and reuse both Skills for read-only checks, setup guidance and rechecks. T3 Code is the reference example. Codex CLI, Claude Code and AGY are planned for M2.
- [Lessons & Harvest](docs/LESSONS_AND_HARVEST.md) — Scope decisions and regression cases from Sheba and Rotom.
- [Artwork](docs/ART.md) and [Credits](docs/credits.md) — Emblem variants, banner sources and attribution.
- [Contributing](CONTRIBUTING.md) and [Security](SECURITY.md) — Verification, contribution and private reporting.

## License

Pryce code and documentation are available under the [MIT License](LICENSE). See the [artwork credits](docs/credits.md#reuse) for the icons, banner and third-party motifs.

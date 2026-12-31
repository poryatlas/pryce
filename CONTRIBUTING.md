# Contributing to Pryce

Read [docs/DESIGN.md](docs/DESIGN.md) and [docs/ROADMAP.md](docs/ROADMAP.md) first. Please [report security concerns privately](SECURITY.md).

## Set up a development environment

Pryce targets a single standalone Rust binary (Linux, WSL2, macOS, and Windows). During the current pre-M1 documentation and visual baseline phase, offline checks require only Git and Node.js 20+. Once M1 initializes `Cargo.toml`, development will require Rust (`rustc` / `cargo` stable, edition 2024).

```sh
git status --short
git diff --check
```

When the Pory Atlas profile repository is checked out alongside this workspace, run its offline documentation checker against Pryce:

```sh
node ../poryatlas/scripts/check-project.mjs . --docs --icon assets/icon.svg --width 72
```

Expected result: `检查通过，README.md ↔ README.zh-CN.md，已核对七份文档。` with zero temporary files written to the working tree.

## Choose checks for your change

| Change | How to test | Expected result |
| --- | --- | --- |
| Documentation or README updates | Run `check-project.mjs . --docs --icon assets/icon.svg --width 72` and scan tracked files for machine-local paths or secrets | Both READMEs agree on prerequisites, status, links, and recovery notes; zero broken relative links or leaked local paths |
| Configuration and Playbooks | Parse the TOML blocks in [Configuration](docs/CONFIG.md) and [T3 Code](docs/T3_CODE.md). Verify references and compare the [Playbook](library/playbooks/orchestrators/t3-code.md) with its local example. | Aliases resolve to the intended accounts. An audit writes nothing. The default Playbook selects no targets. |
| Artwork, icons, or banner updates | Verify `viewBox="0 0 256 256"`, `<title>Pryce · ...</title>`, zero scripts/external refs in SVGs, exact `2172 × 724` (3:1) PNGs, and inspect light/dark themes at 52/24/16 px | All emblems and banners pass Pory Atlas invariants and match [docs/ART.md](docs/ART.md) and [docs/credits.md](docs/credits.md) |
| Rust P0 core & host adapters *(starting in M1)* | Run `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, and verify P0 `src/` stays `<= 5,000` LOC | All offline unit/integration tests pass; live host smoke tests are reported separately from offline tests |

From the first Rust commit, run the P0 production line count in Linux CI. Include shared code and all platform-specific P0 modules. Exclude tests, docs, passive assets and isolated optional observation. Report both the 4,000-line target and the 5,000-line ceiling. Test builds with and without `observe` when it lands.

For a new commercial agent or surrounding tool, use the [Playbook template](docs/SKILLS.md#playbook-template) and its [acceptance checks](docs/SKILLS.md#acceptance-for-each-playbook). Add one tool-specific Markdown file under `library/playbooks/`. Keep shared behavior in [env-audit](library/skills/env-audit/SKILL.md) and [configure-env](library/skills/configure-env/SKILL.md).

Use synthetic settings to check that guidance groups common fixes and leaves exceptions alone. Recheck with corrected inputs. Both steps must leave settings and services untouched. For the T3 example, report live Pi discovery and RPC separately from settings checks.

## Submit a change

1. Create a short-lived topic branch from `main` (e.g., `docs/<topic>`, `feat/<topic>`, `fix/<topic>`) or use an isolated `git worktree`. Keep commits atomic and follow [Conventional Commits](https://www.conventionalcommits.org/) (`<type>(<scope>): <summary>`).
2. Keep changes aligned with [docs/DESIGN.md](docs/DESIGN.md) — especially the 4-command P0 CLI surface, open-source-only Rust adapters (`pi`, `omp`, `dsh`), and the 5,000 LOC P0 ceiling. Update tests and both `README.md` and `README.zh-CN.md` whenever user-facing behavior or status changes.
3. Review `git diff --check` and `git status --short`. Never commit `scratch/`, local configs (`*.local.toml`, `*.local.md`), `secrets.toml`, host runtime state (`auth.json`, `sessions/`), machine-local absolute paths, or temporary screenshots.
4. In the pull request, explain what changed and why, list reproducible verification commands and actual results (separating offline checks, live host tests, and CI), and call out anything left untested and why.

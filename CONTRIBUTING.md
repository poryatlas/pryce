# Contributing to Pryce

Read [docs/DESIGN.md](docs/DESIGN.md) and [docs/ROADMAP.md](docs/ROADMAP.md) first. Please [report security concerns privately](SECURITY.md).

## Set up a development environment

Start on Linux or WSL2 with Git, stable Rust (edition 2024), Cargo, rustfmt and Clippy. The [CLI entry point](src/main.rs) and [integration tests](tests/cli.rs) need no host binaries or credentials. Node.js 20+ is only needed for the optional documentation checker.

```sh
git status --short
git diff --check
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo run --locked -- --version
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
| Configuration and Playbooks | Follow the [M1.1 config example](docs/CONFIG.md#start-with-one-native-profile) in a temporary HOME with an external Pi for a live smoke test. For Markdown checks, compare the [Playbook](library/playbooks/orchestrators/t3-code.md) with the synthetic [T3 example](docs/T3_CODE.md#one-check-across-multiple-instances). | Preview and `show` write nothing. Clean preserves native state. An audit writes nothing, and the default Playbook selects no targets. |
| Artwork, icons, or banner updates | Verify `viewBox="0 0 256 256"`, `<title>Pryce · ...</title>`, zero scripts/external refs in SVGs, exact `2172 × 724` (3:1) PNGs, and inspect light/dark themes at 52/24/16 px | All emblems and banners pass Pory Atlas invariants and match [docs/ART.md](docs/ART.md) and [docs/credits.md](docs/credits.md) |
| Rust P0 core and host adapters | Run the Cargo checks above and verify P0 `src/` stays within 5,000 lines | Offline tests pass. Report live host smoke tests separately. |

[Linux CI](.github/workflows/ci.yml) counts physical lines in all Rust files under `src/`, including platform-specific modules. The target is 4,000 lines and the ceiling is 5,000. Keep tests in `tests/`. When optional observation lands, isolate it from the P0 count and test both feature configurations.

For a new commercial agent or surrounding tool, use the [Playbook template](docs/SKILLS.md#playbook-template) and its [acceptance checks](docs/SKILLS.md#acceptance-for-each-playbook). Add one tool-specific Markdown file under `library/playbooks/`. Keep shared behavior in [env-audit](library/skills/env-audit/SKILL.md) and [configure-env](library/skills/configure-env/SKILL.md).

Use synthetic settings to check that guidance groups common fixes and leaves exceptions alone. Recheck with corrected inputs. Both steps must leave settings and services untouched. For the T3 example, report live Pi discovery and RPC separately from settings checks.

## Submit a change

1. Create a short-lived topic branch from `main` (e.g., `docs/<topic>`, `feat/<topic>`, `fix/<topic>`) or use an isolated `git worktree`. Keep commits atomic and follow [Conventional Commits](https://www.conventionalcommits.org/) (`<type>(<scope>): <summary>`).
2. Keep changes aligned with [docs/DESIGN.md](docs/DESIGN.md) — especially the 4-command P0 CLI surface, open-source-only Rust adapters (`pi`, `omp`, `dsh`), and the 5,000 LOC P0 ceiling. Update tests and both `README.md` and `README.zh-CN.md` whenever user-facing behavior or status changes.
3. Review `git diff --check` and `git status --short`. Never commit `scratch/`, local configs (`*.local.toml`, `*.local.md`), `secrets.toml`, host runtime state (`auth.json`, `sessions/`), machine-local absolute paths, or temporary screenshots.
4. In the pull request, explain what changed and why, list reproducible verification commands and actual results (separating offline checks, live host tests, and CI), and call out anything left untested and why.

# Working on Pryce

Read [CONTRIBUTING.md](CONTRIBUTING.md), [docs/DESIGN.md](docs/DESIGN.md), and [docs/ROADMAP.md](docs/ROADMAP.md) first. Historical predecessor context lives in [docs/LESSONS_AND_HARVEST.md](docs/LESSONS_AND_HARVEST.md); artwork rules and credits live in [docs/ART.md](docs/ART.md) and [docs/credits.md](docs/credits.md).

- **Preserve Pryce's hard scope boundaries**: only open-source `pi`, `omp`, and `dsh` have Rust host adapters (zero commercial agent adapters in `src/hosts/`), P0 production Rust `src/` must stay within the **5,000 LOC** hard ceiling (4,000 LOC target), external host binaries are never bundled, and `pryce clean` must never delete native `roots/` state (OAuth logins or session history).
- **Keep local and temporary files out of commits**: never commit `scratch/`, `*.local.toml`, `*.local.md`, `secrets.toml`, `auth.json`, `sessions/`, downloaded reference artwork, or machine-local absolute paths.
- **Keep bilingual and artwork records in sync**: English is authoritative for internal docs; whenever user-facing behavior, status, links, or artwork change, update both `README.md` and `README.zh-CN.md` (plus `docs/ART.md` and `docs/credits.md` for visual assets).
- **Verify honestly before committing**: run `git diff --check`, offline doc/asset validation (`check-project.mjs . --docs --icon assets/icon.svg --width 72` when Pory Atlas is available), `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, and `cargo test`. Report offline checks, live host tests, and CI results separately, and explicitly note any skipped checks and why.

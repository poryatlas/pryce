# Predecessor Post-Mortem & Harvest Map (Sheba & Rotom)

> **Scope Note for Pryce**: This post-mortem preserves failure lessons and curated content assets from **Sheba** and **Rotom**. In line with Pryce's finalized architecture ([DESIGN.md](DESIGN.md)), **enterprise zero-trust machinery** (such as `clone-id` / `common-dir` `cp -a` defense, endpoint-origin locks, and grant databases) and **commercial closed-source host adapters** (Codex / AGY) are **intentionally left behind** in favor of simpler local/public hygiene and Markdown Playbooks + Skills.

This document distills what failed and what succeeded across the two predecessor prototypes (**Sheba** and **Rotom**) so **Pryce** inherits their genuine insights without repeating their failure modes.

---

## 1. Failure Modes to Permanently Prevent

### Why Sheba (~67.4K LOC src + 105.3K LOC tests) Became Unusable
1. **Defensive over-engineering swallowed developer UX**: Built for a "single user on a local workstation" threat model, yet 67 rounds of convergence produced kernel-level `#!` NUL-truncation simulation, GNU `env -S` C-`isspace` reimplementation, Unicode 17 IDNA tables, and 160KB of per-file SHA-256 manifests — while omitting `--version`, swallowing all CLI argument errors into `invalid command line arguments`, and blocking legitimate workflows.
2. **Missing daily management loop**: 16 top-level commands (4 dedicated to `claim`/`release`/`sync`/`recover` for a single admitted file `.pi/settings.json`), yet **zero** commands for `skill`, `mcp`, `rule`, `profile`, `provider`, or `host` (`model set` only worked for `--scope project`). Users had to hand-edit 3 strict closed-schema TOML files.
3. **Three overlapping onboarding/entry stacks**: `init + export-bin` (v0.1), `preset apply/remove/recover` + `preset-bin` (v0.3 supplement, 3.9K LOC), and `bootstrap + pi-daily + run` (v0.3.1, 5.2K LOC) coexisted with 2 parallel Guardrails engines, 3 Pi footer TypeScript copies, 2 `adversarial-review` skills, and 2 launcher bin directories.
4. **Rigid single-version & binary-SHA-256 pinning + host-internal emulation**: `hosts/pi.py` hit 11.6K LOC and `hosts/codex.py` hit 7.3K LOC trying to replicate host internal globbing, fallback model prediction, extension discovery, and enterprise policy schemas. Every minor upstream update (`codex 0.179 -> 0.180`, `agy 1.6.2 -> 1.6.6`) bricked the toolchain.
5. **Real-world failure patterns that must become permanent regression tests**:
   - **Silent dead launchers & wrong default host**: bootstrapping a single host (e.g., AGY) must never silently export broken shims for uninstalled hosts, hide them from summary output, or leave `[defaults].host` falling back to an uninstalled `pi`.
   - **Self-looping `next_action` & false green lights**: `check` must give one concrete remedy for every blocker (missing binary, version mismatch, missing proxy/env), never report `On-disk passed` / `Native trust trusted` when the host isn't installed, and never cascade `missing_host_binary` into 7 fake `resource_projection_unverified` blockers.
   - **Empty native JSON tolerance**: 0-byte or whitespace-only native JSON files (e.g., AGY `mcp_config.json`, Pi `settings.json`) must not crash read/import with `exit 2`.
   - **Native display names vs. internal IDs**: Real upstream model names contain spaces and parentheses (e.g., `Gemini 4 Hydrogen (Medium)`); redaction/validation must separate secret detection from internal slug syntax.
   - **Unselected catalog providers must never block launch**: Declaring `[providers.openai]` in `host.toml` when no default model is selected (and user is authenticated via native OAuth on another provider) must never fail launch with `exit 3`.
   - **Proxy preservation**: Never scrub `NODE_USE_ENV_PROXY` or break HTTP/HTTPS proxy environments.
   - **Concise default listing & human-readable output**: `model list` must default to configured/relevant entries (not dump 1,696 raw catalog lines), and non-`--json` output must be clean human text (never raw JSON dumps).
   - **Consistent error messaging & `PATH` checks**: `run` and exported launchers must share one clear error format (naming host, expected binary, and config key); `export`/`init` must check `PATH` presence/shadowing and show exact login instructions for managed roots.

### Why Rotom (~62K LOC src + 126K LOC tests) Also Bloated
1. **Unbounded lifecycle scope**: Absorbed dotfiles/shell management (`termcfg`), Herdr workspace/pane resident daemons (`work`), self-updating immutable release CAS/GC (`manager`), exact npm dependency locking, and Linux `subreaper` stop/resume batch supervisors.
2. **Small files did not stop coupling**: Splitting into many ~50–700 LOC modules helped readability, yet domain/adapter boundaries still leaked (e.g., Pi adapter hardcoding specific profile names). **Dependency direction and responsibility caps matter more than file splitting.**

---

## 2. Strengths & Assets Worth Harvesting

### Keep from Sheba (Simplified for Pryce)
- **Clear layered boundaries & field provenance** (recast into Pryce's `3 × 2` Public/Local Profile model with transparent `pryce show` provenance).
- **Zero-secret echoing & native runtime respect** (never print/embed plaintext secrets in compiled files or logs; keep OAuth logins and session histories owned by each host).
- **Clean terminal + T3 Code launcher execution** (Unix `exec`, clean stdout/stderr for RPC/ACP, zero interactive shell rc dependency).
- **Honest status separation** (never fabricate green checks, never guess unknown states like approval status, never cascade missing-binary blockers into fake downstream errors).

*(Deliberately declined from Sheba to prevent bloat: `clone-id` / Git `common-dir` copy-safe grant engines, untrusted-repo zero-trust sandboxing, SHA-256 shim lock manifests, and runtime adapters for closed commercial hosts.)*

### Keep & Selectively Harvest from Rotom
- **Model layering**: Portable model capability templates → provider routes → per-host `native` compatibility maps (e.g., thinking-level mapping, `maxTokensField`).
- **Non-blocking missing credentials**: Unconfigured routes stay unavailable without blocking startup of configured routes.
- **Ergonomic CLI conventions**:
  - `--format auto|human|json` (human summary on TTY, single-line JSON on pipe) and `--details` expansion;
  - Interactive guidance on TTY + strict `--no-input` automation contract;
  - `config show / set / unset` and guided setup/connection workflows;
  - `NO_COLOR` / ASCII fallback.
- **Ownership mindset**: Clean distinction between `INITIALIZE` (write once, respect user edits), `FIELDS` (managed keys), and `RUNTIME` (native-owned OAuth/sessions).
- **Curated passive content worth reviewing and importing (preserving upstream `LICENSE`/`NOTICE`)**:
  - Shared model catalog & provider definitions (e.g., Kimi, GLM, DeepSeek, Claude templates);
  - Practical reusable skills: `repo-navigation`, `safe-linux-scripting`, `cpp-bounded-investigation`, `neovim-plugin-development`, `long-command-handoff`, paired with Sheba's `adversarial-review` and `multi-model-collab`;
  - Concise engineering rules (including the 4-line surgical-changes rule) and daily prompts (`do` / `review`).

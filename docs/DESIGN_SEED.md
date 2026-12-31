# Macro Product & Architecture Seed (`sheba-next`)

> **Working Name**: `sheba-next` (placeholder until final product/CLI name and GitHub repo are decided)  
> **Origin**: Clean-slate macro redesign synthesized from two-round architecture discussion (Gemini 4 Neon × GPT-6.3 Astra), drawing on the proven strengths of Sheba and Rotom while eliminating the structural causes that inflated both to >60K LOC.

---

## 1. Product Thesis & Hard Boundary

### One-Sentence Identity
Let developers declare the **models, skills, rules, MCP servers, and profiles** they want per machine and per project, then **deliver those choices safely and transparently** when launching their existing Coding Agents from either a **terminal** or an **orchestrator (such as T3 Code)**.

### The Golden Boundary
Both predecessor projects (Sheba at 67.4K LOC and Rotom at 62K LOC) lost usability for the exact same reason: **they tried to own the consequences of launching an agent** (Rotom took over runtime package locking, subreaper process supervision, terminal dotfiles, and self-updating; Sheba tried to emulate every upstream host's internal model/extension/policy resolution and patch third-party source trees).

This project owns strictly two things:
1. **Declared Choices** (portable defaults, machine-local private bindings, project overrides, and clear provenance);
2. **Safe Delivery** (translating explicit selections into bounded launch inputs or explicit public project files, while enforcing practical private-project boundaries).

| Inside Core | Companion / Independently Distributed | Explicitly Outside Scope |
| --- | --- | --- |
| Portable config, machine bindings, project overrides & provenance | Bundled passive Starter Pack (versioned data, zero code coupling) | Installing, upgrading, or pinning/patching host binaries or npm trees |
| Agent discovery, profiles, typed resources (`skill`/`mcp`/`rule`/`ext`), grants | Executable host extensions (Pi Guardrails, Footer, themes, Perry) | Resident process/session supervision, subreaper stop/resume |
| Unified launch planner (`run` + `export` launchers for terminal & T3 Code) | Workbench multiplexer & Neovim diff review (`mux` + `ReviewBridge`) | Dotfiles & toolchain locking (delegate to Pixi / chezmoi) |
| Machine-local network/proxy profiles & guided native credential connection | Thin editor frontend (`*.nvim` consuming versioned `--json`) | Reimplementing host internal resolvers, auth stores, or sandboxes |
| Capability-graded compatibility & honest readiness diagnostics | — | Fabricated token/billing estimates or session-transcript scanning |

---

## 2. Minimal User Mental Model (4 Concepts + 1 Invariant)

Replace multi-dimensional configuration mazes with **4 user-facing concepts**:

| Concept | User Question | Notes |
| --- | --- | --- |
| **Agent** | Which installed Coding Agent am I using? | `instance` is merely an optional named account/root under an Agent; launch `surface` (terminal, RPC, ACP, app-server) is auto-detected. |
| **Profile** | Which reusable bundle of defaults do I want? | Flat selection of catalog items. Eliminates separate "preset" vs "profile" vs "starter" systems. |
| **Catalog** | Which models, providers, skills, MCPs, rules, or extensions can I choose? | Unified typed IDs: `skill/<id>`, `mcp/<id>`, `rule/<id>`, `ext/<id>`, `provider/<id>`, `model/<id>`. |
| **Project** | What changes in this checkout, and which private items are allowed here? | Global / Machine / Project are storage layers shown during edit & `--explain`; supports repo-tracked (`project`) and repo-clean (`project-local`) overrides. |

### Central Invariant
> **`Catalog membership` ≠ `Selection` ≠ `Authorization` ≠ `Observed runtime use`**

- Declaring a provider/model in the catalog makes it *available to choose*, never a startup blocker when unselected.
- Selecting an item does not authorize private access without a valid project grant.
- Delivering launch inputs or writing config does not claim runtime observation without actual evidence.

---

## 3. Delivery Architecture

### Three Clear Delivery Contexts (No Global Shared-File Mutation Engine)
Drop the global shared-file 3-way write transaction engine (`claim` / `release` / `sync` / `recover` against `~/.pi/agent/settings.json`, `~/.codex/config.toml`, etc.) from the core.

| Context | Delivery Mechanism | Boundary |
| --- | --- | --- |
| **1. Per-session agent** (terminal, Pi `--mode rpc`, Codex `exec`, AGY standalone/ACP) | **Launch-time delivery (primary)**: native CLI flags, sanitized env, and tool-owned generated files / isolated directories | Zero writes to user's shared `~/.pi`, `~/.codex`, `~/.gemini` configs |
| **2. Reused multi-workspace daemon** (e.g., T3 Code `codex app-server`) | **Workspace-independent public defaults** at process startup | Strip unauthorized private bindings; never pretend startup `cwd` isolates later RPC threads |
| **3. Repository-native discovery** (public project resources needed by reused daemons or teammates without the CLI) | **Explicit one-shot rendering**: `<cli> resource render --agent <id> [--dry-run]` | Public portable content only; refuse collisions without silent overwrite; existing mixed files (`AGENTS.md`) get diff/snippet only; **no ledger or recovery engine** (Git owns review & rollback) |

---

## 4. Compatibility & Security Boundaries

### Capability-Graded Evidence (No Fragile Universal Pinning)
Stop hard-failing (`exit 5`) every time an upstream CLI releases a patch update (e.g., Codex `0.179 -> 0.180`, AGY `1.6.2 -> 1.6.6`), and remove mandatory single-version binary SHA-256 lockouts.

| Capability Tier | Behavior on Unverified Upstream Version |
| --- | --- |
| Discovery, `--help`/`--version`, ordinary native launch without managed private isolation | **Allowed**, clearly disclosing `unverified (tested: X.Y.Z)` |
| Documented public launch flags & resource projection | Use supported interfaces with bounded compatibility checks |
| Private projection isolation, endpoint lock, discovery suppression | Require evidence for the specific boundary; **never silently downgrade a requested protection** (optional cosmetics may warn & skip; security guarantees fail closed) |
| High-intrusion extensions (Guardrails patching, native shared writes) | Live outside core in separately versioned companion packages |

### Narrowed, Honest Security Promise
**"Guarantee what we deliver and strip what we manage; do not attempt to sandbox an unmodified native agent binary."**

Keep these 4 high-value, low-complexity boundaries:
1. **Zero plaintext secrets** in Git, project configs, exported launchers, or diagnostic output; never open native `auth.json` or `sessions/`.
2. **Untrusted project boundary**: repo configs can only reference logical IDs — never `base_url`, `env_var`, network proxies, executable commands, or self-grants. Endpoint-origin locks live strictly in `0600` machine config.
3. **Copy-safe private grants & revocable private projections**: machine-private resources/providers default to `granted-projects`, verified against canonical Git `common-dir` + worktree back-pointer (blocking `cp -a` bleed), projected only into non-Git revocable directories.
4. **Reused daemon boundary**: public-only delivery on shared multi-repo processes (`codex app-server`), stripping unauthorized managed private `env_var`s.

### Explicit Deletions from Host Adapters (How Adapters Stay 1–2K LOC)
Every host adapter has strictly **5 responsibilities**: (1) locate binary & report capabilities, (2) classify invocation mode / effective workspace / process-reuse boundary, (3) translate explicit managed selections to supported native inputs, (4) detect direct delivery conflicts (endpoint overrides, conflicting private flags), and (5) report unsupported/uncertain states honestly.

**Explicitly banned from host adapters**:
- Reimplementing host model fuzzy matching, glob/brace expansion, or JavaScript `minimatch`;
- Predicting native `auth.json` availability or saved-session fallback selection;
- Rebuilding host recursive extension/package discovery graphs or enterprise policy schema engines;
- Patching third-party extension source trees inside the core;
- Exhaustive upstream CLI parser replication (keep bounded recognition of mode, cwd, managed selectors, and conflicting overrides).

---

## 5. First-Class Network/Proxy & Credentials (WSL2 + T3 Code Reality)

### Machine-Local Declarative Network / Proxy Profiles
Because orchestrators like T3 Code spawn agent launchers directly without sourcing `~/.zshrc` or custom shell scripts, machine-local `host.toml` (`0600`) supports bounded declarative network profiles:

```toml
[network]
default = "wsl"

[proxies.wsl]
http_proxy = "http://127.0.0.1:7890"
https_proxy = "http://127.0.0.1:7890"
no_proxy = "localhost,127.0.0.1"
node_use_env_proxy = true

[agents.pi]
proxy = "wsl"
```

- Injected identically for terminal and T3 Code launches (eliminates wrapper scripts).
- Rejects embedded credentials and shell expressions; projects cannot select or override proxies.
- Preserves required orchestrator environment variables (`T3_MCP_*`, etc.) and never scrubs `NODE_USE_ENV_PROXY`.

### Credential Precedence
1. **`native` (default)**: Native host owns OAuth/API-key storage & refresh. `<cli> model connect <id>` guides login against the exact target agent & account root (eliminating wrong-root login mistakes).
2. **`env`**: Explicit environment variable present in the launching environment.
3. **External credential helper (optional)**: Fixed, trusted helper wrapping final `execve` with authorized references (keeps core zero-secret-open). *(See Open Decision #2 below on whether to also allow an optional local `0600 secrets.toml`.)*

---

## 6. Passive Starter Pack vs. Executable Extensions

- **Bundled Pure-Data Starter Pack** (separately versioned data, zero hardcoded logic in core):
  - `minimal` — native host behavior + config/diagnostics;
  - `daily` — curated engineering rules, repo navigation, safe scripting, practical prompts, optional model catalog (selectively harvested from Rotom + Sheba);
  - `review` — adversarial review & bounded investigation skills/rules.
  - Note: even Markdown skills can contain scripts and MCP declarations invoke executables; the bundled default pack stays strictly passive, while executable dependencies require explicit separate opt-in/install and preserve full upstream `LICENSE`/`NOTICE` files.
- **Executable host extensions** (Guardrails, Footers, Themes beyond plain data, Perry): independent native packages referenced by name/compatibility, never source-patched by core.

---

## 7. Target 9-Command CLI Surface

All commands share: human-first default output, versioned `--json`, `--no-input`, `--dry-run` on mutations, `--version`, `PATH` precedence warnings on export, real native model names in display (decoupled from internal ID slug rules), and categorized safe argument errors (no raw secret echo, no swallowed generic errors).

| Command | Purpose |
| --- | --- |
| `<cli>` / `<cli> check [agent]` | Single read-only diagnostic & readiness model (bare command = compact status; `check` = full provenance, blockers, 1 concrete next action) |
| `<cli> init [agent]` | Discover installed agents, configure only selected agent(s), set default agent if unset, pick starter pack, optionally export launchers & check `PATH` |
| `<cli> run [agent] [-- ...]` | Unified launch entrypoint using the same immutable `LaunchPlan` |
| `<cli> export [agent]` | Create, inspect, prune launchers in one single bin directory (with copy-ready T3 Code paths & `PATH` check) |
| `<cli> model` | `list` (configured by default; `--all`, `--provider`, `--search`) / `add` / `connect` / `use` / `remove` |
| `<cli> profile` | `list` / `show` / `create` / `use` / `remove` |
| `<cli> resource` | Manage `skill/*`, `mcp/*`, `rule/*`, `ext/*`: `list` / `add` / `enable` / `disable` / `render` / `remove` |
| `<cli> config` | `show [--explain]` / `set` / `unset` (including agent paths, defaults, `[network]` / `[proxies]`) |
| `<cli> grant` | `list` / `allow` / `revoke` (copy-safe clone/worktree authorization) |

---

## 8. Macro Layering & Structural Anti-Bloat Guardrails

```text
CLI / JSON / Optional thin UI
            ↓
   Application Operations
            ↓
Catalog + Config → Selection → Authorization
                                    ↓
                          Immutable LaunchPlan
                                    ↓
                      Adapter Rendering → Executor
```

**Enforceable CI guardrails (not just prose rules)**:
1. **Aggregate LOC budgets in CI**: **8–12K LOC** for shared core; **~1–2K LOC** per host adapter (counted across split submodules so splitting files cannot hide bloat). Exceeding budget requires removing responsibility or amending scope explicitly.
2. **Import-boundary tests**: domain policy cannot import host modules; launch infra cannot import starter content; core cannot import companion packages.
3. **Pure adapter contract tests**: resolution/planning performs zero filesystem writes, zero subprocess spawns, and zero credential reads; only the executor has side effects.
4. **Single `LaunchPlan` source of truth**: `check`, `run`, and `export` share one immutable plan representation.
5. **Host-independent releases**: Pi + Codex form Milestone 1; AGY ships capability-by-capability; DSH / Claude Code never block other hosts.

### Decisive Milestone-1 Acceptance Scenario
A developer on **WSL2 Linux** behind an HTTP proxy (`HTTP_PROXY`/`HTTPS_PROXY` + `NODE_USE_ENV_PROXY=1`), with an existing native OAuth login (e.g., Google) and an unconfigured API-key route (e.g., OpenAI) declared in the catalog, configures Pi (and Codex) via `<cli> init` and launches cleanly from **both terminal and T3 Code** — with **zero hand-written wrapper scripts, zero credential copying, zero false blockers, and zero breakage on minor upstream CLI updates**.

---

## 9. Open Decisions to Settle First (Before Writing Formal Spec)

0. **Project & CLI Name**: Pick final name (collision-checked across macOS/Linux/WSL2) before creating the GitHub repository.
1. **Bare-Native Invocation Boundary**: Confirm accepting that dynamic/private configuration requires launching via `<cli> run` or exported launchers, while bare native `pi`/`codex` relies on explicit `resource render` for public repo assets (no global `~/.pi`/`~/.codex` mutation engine in core).
2. **Non-Shell API-Key Ergonomics (T3 Code without 1Password/pass)**: Stick strictly to `native` + `env` + optional external credential helper, OR also support an optional machine-local `0600 secrets.toml` with hidden-input entry (like Rotom's `model key`) for custom OpenAI-compatible gateways that lack native `auth.json` storage?
3. **Companion Scope (`mux` + `ReviewBridge`)**: Confirm extracting `mux` (`rex`/`tmux`) and `ReviewBridge v1` (Neovim diff review) completely out of this repository into a separate companion tool/repo (or deferring them until core M1 is proven daily).

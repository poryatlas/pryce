# Pryce design

[Getting started](../README.md) · [Configuration](CONFIG.md) · [T3 Code](T3_CODE.md) · [Roadmap](ROADMAP.md) · [Artwork](ART.md) · [Predecessor lessons](LESSONS_AND_HARVEST.md)

The M1.1 development build covers the single native Pi workflow below. The read-only Markdown checks in section 8 are available independently. Sections 1–7 and 9–11 describe the full design, including later milestones. See the [roadmap](ROADMAP.md) for pending live acceptance.

## M1.1 · One native Pi Profile

The Linux/WSL2 slice exposes four commands for one explicitly named Profile per operation. A bare `pryce` displays help, and `--help` and `--version` remain available.

```text
pryce init pi-work --host pi [--no-input]
pryce show pi-work
pryce apply pi-work [--dry-run]
pryce clean pi-work [--dry-run]
```

- Accept `--config-dir <path>` before or after the subcommand. Follow the Linux/WSL2 [directory defaults, precedence and path resolution](#platform-defaults). Allow top-level L2 `data_dir`, `tools_dir` and `bin_dir`. `init` fills in missing `config.toml`, `config.local.toml`, `.gitignore` and `profiles/pi-work.toml`. The Profile contains only `host = "pi"`. Reject unsupported configuration fields.
- Resolve an explicit `[hosts.pi]` `executable` first. An invalid override is an error. Without an override, check only `<tools_dir>/pi/current/bin/pi`. Pi is installed independently of Pryce. `show` separately reports source configuration, published state and the executable. `show` and both dry runs write nothing.
- Publish `<bin_dir>/pi-work` as a symlink to Pryce. Its adjacent `.pi-work.pryce.json` locator has `version`, `profile` and `spec`. The `spec` value points to the absolute `<data_dir>/compiled/profiles/pi-work/launch.json`. Keep the canonical config directory, name and host in `<data_dir>/profiles/pi-work/owner.json` across cleanup.
- Locate the named symlink before resolving its target. For invocation by name, use `PATH` only to locate the launcher. Use its absolute path for T3 Code. The launcher uses the published paths without loading a shell startup file or relying on caller-supplied Pryce variables. Hand off to Pi with Unix `exec`, preserving the caller's arguments, working directory and streams. Set `PRYCE_PROFILE=pi-work` and `PI_CODING_AGENT_DIR=<data_dir>/roots/pi-work` for Pi.
- Leave an identical publication untouched. For a changed publication or interruption, clean with the original config and paths before applying again. Clean before moving directories. `clean` removes only matching, registered artifacts and preserves the owner record, user replacements, roots (including login, history and preferences), tools and configuration.

Project overlays, accounts, environment overrides, proxy selection, `--install`, `--starter`, `--json`, bare listing and snapshot restore belong to later milestones. The [walkthrough](CONFIG.md#start-with-one-native-profile) exercises the current interface.

## 1. Scope and Acceptance Criteria

Pryce lets a developer use the same isolated agent Profile from a terminal and T3 Code. `apply` compiles configuration and assets ahead of time. Each native host owns its login, sessions and databases.

| Responsibility | Delivery | Boundary |
| --- | --- | --- |
| P0 managed Profiles | One Rust binary for `pi`, `omp` and `dsh`, with layered configuration and multi-call launchers | Four subcommands, 4,000 production LOC target, 5,000 hard ceiling across all platforms |
| P0 common assets and environment setup | Repository `library/`, a user-editable global manifest, Markdown Playbooks and Skills | T3 Code, commercial agents, shells and editors have no dedicated Rust adapters |
| P1 optional observation | `observe` feature, optional lifecycle recording, `ps`, `stats` and a retrospective Skill | No P0 dependency on P1, daemon, process control console or commercial configuration writes |

Linux and WSL2 come first. Native macOS and Windows parity follows in v0.4. See the [roadmap](ROADMAP.md) for platform verification and release targets.

### Full M1 acceptance criteria

- Launch `pi-fast` and `pi-work` from a terminal and from T3 Code without a shell startup file. Verify separate host roots, intact RPC streams and the selected network policy, including with custom config, data and bin directories.
- Run two projects concurrently through `pi-work`. They share its native login while receiving their own model and asset selections. Neither project rewrites shared settings.
- Refuse an unavailable required binding, conflicting credential, missing executable or failed required proxy with one concrete fix and a nonzero exit. Keep unrelated Profiles usable.
- Detect unapplied edits, preview a change, interrupt publication, recover one Profile and repeat the apply without writing anything. Preserve native preferences, credentials and histories across recovery and cleanup.
- Check selected T3 provider instances in one read-only pass. Group shared discrepancies and instance exceptions, explain manual fixes and recheck after the user makes changes. Distinguish missing settings from settings that cannot be inspected.

### Scope limits

No bundled host binaries, Node or Bun. No custom package manager, immutable release store, grant database, clone identity engine or binary hash pinning. No host source patches, simulated host configuration parser, `HOME` spoofing, shell wrapper generator, background watcher or proxy daemon. Multiplexers and editor bridges remain separate tools. [Lessons & Harvest](LESSONS_AND_HARVEST.md) records why.

## 2. From Input to Result

```text
Global + Profile + registered project inputs
  → show / apply --dry-run   resolve layers, check bindings, compare with disk
  → apply                   stage changes, save previous state, publish per Profile
  → launcher + locator      find the compiled Profile and its project index
  → launch                  select overlay, bind credentials, resolve proxy, exec/spawn
  → native host             own OAuth, preferences, history and sessions

Global Playbook selection + local target list
  → env-audit               read only, produce one combined diff
  → configure-env           explain shared fixes and per-target exceptions
  → env-audit               recheck after the user changes settings
```

The second workflow is independent. `pryce apply` never changes T3 settings or restarts a service. A failed T3 audit cannot prevent local Profile use.

### Planned reporting across Profiles

Bare `pryce` summarizes Profiles. `show` resolves the input again and compares the effective non-secret plan, owned outputs, launcher and locator against the last successful publication. Compare managed fields by value and selected asset content, ignoring formatting and unmanaged UI edits. Secret rotation affects readiness without invalidating a reference. No watcher or background state is needed.

```text
PROFILE   HOST   CONFIG   APPLIED   BINARY   PROXY
pi-fast   pi     valid    current   ready    off
pi-work   pi     valid    outdated  ready    ready

pi-work: configuration changed since last apply
  → pryce apply pi-work
```

`CONFIG` reports source validity. `APPLIED` is `current`, `outdated`, `missing` or `unknown` when comparison is inconclusive. Invalid input never yields a new `current` assessment. A current plan can still have a missing credential or binary. `show --project .` includes the matched root, project ID, overlay status and field sources. Give one remedy per cause, including the correct config directory and project scope. Show login commands for the managed root, missing or shadowed bin entries, unsupported fields and external discovery. Keep human and `--json` output consistent and redacted.

## 3. Paths, ownership and recovery

### Platform defaults

| Platform | Config | Data | Launchers |
| --- | --- | --- | --- |
| Linux / WSL2 | `$XDG_CONFIG_HOME/pryce` or `~/.config/pryce` | `$XDG_DATA_HOME/pryce` or `~/.local/share/pryce` | `~/.local/bin` |
| macOS | `~/Library/Application Support/pryce` | `~/Library/Application Support/pryce/data` | `~/.local/bin` |
| Windows | `%APPDATA%\pryce` | `%LOCALAPPDATA%\pryce` | `%LOCALAPPDATA%\pryce\bin` |

Management commands use `--config-dir` > `PRYCE_CONFIG_DIR` > platform default. Data uses `PRYCE_DATA_DIR` > L2 `data_dir` > platform default. L2 `tools_dir` and `bin_dir` override `<data_dir>/tools` and the platform launcher default.

Resolve relative `--config-dir`, `PRYCE_CONFIG_DIR` and `PRYCE_DATA_DIR` paths from the management command's working directory. Resolve relative `data_dir`, `tools_dir`, `bin_dir` and `[hosts.pi] executable` in `config.local.toml` from the config directory. Expand `~` using `HOME` in either case. Keep the config tree portable with optional, ignored local companions. The tree below includes planned entries.

```text
<config_dir>/
  config.toml                 global defaults and asset selections
  config.local.toml           machine paths, proxy, accounts and environment
  secrets.toml                optional private key store
  profiles/<name>.toml        Profile settings + optional <name>.local.toml
  projects/<project-id>.toml  local project overrides
  assets/                     skills, rules, prompts, MCP and model definitions
  playbooks/                  base Markdown + optional *.local.md
<data_dir>/
  tools/<host>/<version>/     external installations
  profiles/<name>/            ownership and coordination across apply and clean
  compiled/
    profiles/<name>/          LaunchSpec, owned outputs and project index
    projects/<id>/<name>/     process-scoped overlays
    backups/last/<name>/      previous managed state for this Profile
  roots/<name>/               native runtime where the host supports relocation
  runs/                       optional P1 records
<bin_dir>/
  pi-work                     launcher pointing to pryce
  .pi-work.pryce.json         locator for that launcher
```

### Finding the first LaunchSpec

`apply` writes a small, non-secret locator beside each generated launcher. It identifies the Profile, format version and absolute spec path. Resolve the invoked path before following the final symlink. For a bare launcher name, locate the invoked entry via the caller's `PATH`. This lookup never selects a host binary. T3 uses the absolute launcher path on its server.

The spec holds resolved paths and takes precedence over management directory variables inherited at launch. The full design also stores the optional secret file **path**, binding names and the project index. Fail on a missing, mismatched or unreadable locator, incomplete publication or unsupported spec version. Never search other data roots for a same-named Profile. Clean before moving the launcher or tools, then apply from the new paths.

Check ownership separately for the launcher and the persistent identity. Reserve a Profile name in the data directory for its canonical config directory and host. Keep that small ownership record outside disposable outputs across clean. Refuse a different owner before touching outputs, backups or native state. A new bin directory resolves only a launcher collision. Use a distinct Profile name or independent data directory for conflicting identities. When the host owns its named profile path independently, require a distinct native name as well. Never silently adopt an existing login.

### Safe publication and recovery

M1.1 uses [clean followed by apply](#m11--one-native-pi-profile). The full design adds coordinated snapshots and restore.

1. Resolve and validate a single Profile before writing. A dry run reports the proposed managed changes and missing prerequisites without downloading, installing or modifying files. A second identical apply leaves the previous backup and generation untouched.
2. Serialize apply, restore and clean with the same per-Profile write lock. A launcher takes a shared lock after locating the Profile, rechecks the locator and reads one matching spec/index/overlay generation under that lock. Release it at process handoff, never for the lifetime of a session. This covers Pryce's handoff only. The host controls subsequent reads and reloads of its own files.
3. Stage replacements beside their destinations and save the previous managed fields, generated outputs, launcher and locator in `compiled/backups/last/<name>/`. Record absent entries too. Preserve unowned fields and reject ambiguous or changed inputs before replacement. Never snapshot whole native roots, credential stores, logs or sessions.
4. Mark publication in progress before replacing live files. Replace files individually by rename and publish the matching spec/index and locator last. Clear the marker only on success. A launcher refuses an incomplete generation. This is per-Profile recovery across filesystems, without a claim of system-wide atomicity.
5. On error restore the previous managed values and remove only newly created owned entries. After interruption, `show` points to `pryce apply <profile> --restore`. Preview with `--dry-run`. Restore uses the saved before-values, preserves later unmanaged edits, and stops on conflicting changes to owned fields. Never overwrite the only recovery snapshot during a retry. Keep a failed recovery marked incomplete. A bulk apply reports each result and exits nonzero if any Profile failed.
6. `clean` previews or removes only recorded regenerable files, matching launchers and locators. Verify ownership again and skip user replacements. Keep recovery snapshots, config sources, tools, runs, T3 settings and all native roots, including native named profiles outside the data directory. Never follow a launcher symlink to delete its target.

### Planned onboarding and asset delivery

`init` asks at most three questions about host selection, proxy and starter assets. `--no-input` uses defaults. Write a minimal native Profile, commented configuration and ignore rules for local overrides, secrets, projects and host state. Preserve existing files. For a cloned config, scaffold missing local templates and list unresolved bindings and tools. No Git initialization is required.

The repository's `library/` is the source for universal Skills, Rules, Prompts and Playbooks. Include versioned passive starter files as resources in the release binary. `init --starter` copies missing files into the config tree and seeds the editable global manifest on first creation. Show suggested additions for an existing manifest. Never overwrite local changes or activate a removed item. No source checkout, remote fetch or hidden runtime layer is required. Test with only the released binary present.

## 4. External tools and installation

Resolve each host from an explicit local executable override or the selected installation under `tools_dir` (default `<data_dir>/tools`). Avoid scanning global npm, Bun or system installations. Report the selected path and version. Check the launcher directory on `PATH` separately.

The planned `apply --install` option requests missing tools through the official distribution channel, using an isolated npm/Bun prefix or official archive and the global proxy policy. Verify that the executable exists before publishing a launcher. Keep external installations separate from Profile rollback. `init` and launches never download tools. Use a manual migration guide for existing installations.

## 5. Six-layer configuration

This section describes the full resolver. M1.1 accepts only the inputs in the [single Pi slice](#m11--one-native-pi-profile).

A **Profile** is the only runnable identity. Resolution is layer-first. Within one layer, more specific selectors apply later. There is no inheritance DSL or implicit built-in global layer.

| Order | Source | Selectors in order |
| --- | --- | --- |
| L1 Global base | `config.toml` | `common` → `hosts.<host>` |
| L2 Global local | `config.local.toml` | `common` → `hosts.<host>` |
| L3 Profile base | `profiles/<name>.toml` | `settings` |
| L4 Profile local | `profiles/<name>.local.toml` | `settings` |
| L5 Project shared | `<project>/.pryce.toml` | `common` → `hosts.<host>` → `profiles.<name>` |
| L6 Project local | `projects/<project-id>.toml` | `common` → `hosts.<host>` → `profiles.<name>` |

Later scalars replace earlier ones. Tables merge by key except for atomic account and proxy definitions. Lists replace, including an empty list. A delta removes first, then appends unique IDs in order. Reject overlap between `remove` and `add`. Keep field provenance. Unknown keys, wrong types and unknown asset IDs fail validation. Empty or whitespace-only native JSON is safe to inspect. Report malformed nonempty files before attempting any write.

### Models, accounts and roles

See [the complete six-file example](CONFIG.md) for two providers, an optional route and per-host role assignments.

- L1–L4 define `[models.<alias>]` with native `id` and `account`. L2/L4 bind `[accounts.<name>]` as one unit of provider, protocol, endpoint and authentication. Replacing a binding requires a complete definition. Two accounts for one provider require distinct native provider IDs where supported, otherwise use separate Profiles.
- `models` selects enabled aliases. `model` selects the default. If the list is absent, include the selected default and assigned roles. An explicit list must contain them. With no model selection, leave native defaults and login to the host. `roles` maps supported role names to aliases only in matching `omp` or `dsh` selectors. Reject it in `common` and on Pi.
- The default, assigned roles and enabled MCP services require their selected bindings. Missing credentials on unused catalog entries never block launch. Report unavailable optional routes and omit them from the usable set. Reapply to publish newly available routes. If an optional credential disappears after publication, suppress that route for the process. If the host cannot isolate it and could use a different account, stop that Profile and request reapply to remove the route.
- Model compatibility tables under `native.pi`, `native.omp` or `native.dsh` can carry options such as `compat` and `thinkingLevelMap`. Reject managed identity, endpoint, credential or launch overrides inside them. Keep internal aliases separate from native names, which may include punctuation and spaces.
- L5/L6 may choose only an enabled alias with the same account as the inherited default or role slot. Forbid new slots, catalog or enabled-set changes, credentials, executable paths, roots, raw network definitions, environment overrides and native passthrough there. L6 alone may select a previously defined proxy or `off`.

### Credentials and environment

`native` leaves authentication to the host. `env` names a source variable. `secret` names an entry in a user-owned private `secrets.toml` (Unix `0600`, equivalent user-only ACL on Windows). Resolve references at launch, including MCP references. Never place credential values or authenticated URLs in arguments, compiled files, backups, diagnostics or T3 setting proposals.

Check conflicts at apply and again before handing off a selected explicit binding. [Pi's credential order](https://github.com/earendil-works/pi/blob/main/packages/coding-agent/docs/models.md) gives saved credentials precedence over model-file and environment keys. Changing environment variables alone cannot guarantee the selected account. Inspect only the necessary binding metadata. If the host could prefer a conflicting credential, refuse that binding and explain how to use a separate Profile or resolve it through the host. Never delete or rewrite native auth. Reject conflicting caller overrides of managed identity where supported and disclose unsupported isolation cases.

L2 `[env]` and top-level `unset_env` set shared non-secret values and removals. L4 overrides by variable name. Reject a name set and removed in one layer. Protect credentials, endpoints, host identity, proxy controls, `PATH`, `PRYCE_*` and `T3_MCP_*`. Resolve named sources before clearing conflicting inherited host and credential variables. Preserve terminal settings, transport variables and unrelated parent environment. Inject only the selected bindings. The six layers affect launched processes. They never synchronize T3 provider settings.

### Proxy resolution and performance

- Define named proxies only in L2/L4. Select through L1–L4, permitted L6 selection, then a one-shot `PRYCE_PROXY=<name|off|inherit>`. `inherit` keeps inherited proxy variables. `off` clears them. A named proxy replaces conflicting values.
- Try ordered HTTP or SOCKS5 candidates by TCP reachability. A local `resolve_cmd` is an executable path or argv array, with no shell interpolation. Capture its output privately, validate one endpoint and probe it. Never forward helper output to a protocol stream. TCP reachability says nothing about gateway authentication.
- Initial defaults are 100 ms per TCP candidate, 500 ms per helper and 1 s total, including name resolution. Cap each step at the remaining budget, stop a timed-out helper and respect the overall deadline. Measure Linux and WSL2 before tuning. On exhaustion default to `on_down = "fail"`. Only explicit `direct` clears proxy variables and proceeds.
- Set upper/lowercase HTTP, HTTPS, ALL and NO proxy variables consistently and honor the selected Node proxy setting. Report unsupported protocols per consumer. `show` reports reachability and elapsed probe time without external service requests.
- Benchmark warm dispatch to a fake host with proxy off and no external helper. Target roughly 1 ms of dispatcher overhead. Report p50/p95 separately for dispatch, credential checks, proxy selection and end-to-end launch. Never promise sub-millisecond network or script execution.

### Asset selection

Shared asset lists include skills, rules, prompts and MCP references. Assets may restrict compatible hosts. Report automatic filtering of incompatible `common` selections and reject incompatible explicit host/Profile selections. Playbook selection belongs to L1/L2 only. Its content follows the two Markdown layers in section 8.

## 6. Project overlays and host capabilities

### Registration and invalidation

1. `apply <profile> --project .` registers the canonical project root for that Profile. Store the canonical path and stable local ID in the compiled index and write `compiled/projects/<id>/<profile>/overlay.json`. `show --project .` can preview the ID before registration. Never modify the repository or its Git metadata.
2. Match the canonical working directory or its nearest registered ancestor by complete path components. A nested registration wins. With no match, use the base Profile. Never discover a new project from an unregistered file at launch. No Git call or asset scan is needed.
3. Tag overlays with the published base generation. A changed base invalidates dependent overlays. A project apply compiles against the current base, publishing changed base inputs first within the same Profile operation. A registered but missing or stale overlay blocks that launch with the exact reapply command. Never fall through to a parent registration.
4. Source edits take effect only after apply. `show` and dry run detect pending L1–L6 or asset changes. The launcher reads the last published generation without rescanning sources. Reapply at the project root after edits. `clean <profile> --project .` removes only that exact registration and owned overlay, revealing any parent on the next launch. After a move, unregister the old path by its recorded absolute path even if it no longer exists, then register the new one.
5. Deliver overlays with per-process flags, environment or independent patch files. Never switch a shared Profile file at launch. Concurrent projects share its native login. Use separate Profiles for independent identities.

### Host capability matrix

These are public interface targets. For each field and host, test selection, addition, replacement, removal and empty-list reset separately. Reject unverified or unsupported project operations at apply time. A Profile projection does not imply that the same field is overridable per project.

| Capability | Pi (M1) | OMP (M2) | DSH (M2) |
| --- | --- | --- | --- |
| Native isolation | `PI_CODING_AGENT_DIR` | `OMP_PROFILE`, native named directory | `DSH_HOME` |
| Models | `settings.json` defaults and `models.json` | `config.yml` model roles and `models.yml` | Provider rows in one supported `cordis.patch.yml` template |
| Roles | Reject | `modelRoles` including plan and task | Only roles verified in the template |
| Resources | `skills/`, `prompts/`, `AGENTS.md`, `mcp.json` | Skills and native MCP, verify `RULES.md` for task agents | Skills, instructions and MCP entries verified for the selected template |
| Project delivery | Explicit model and resource arguments | Process-only `--config` | Independent `--patch` with complete affected rows |

- [Pi CLI](https://github.com/earendil-works/pi/blob/main/packages/coding-agent/docs/cli.md) allows explicit resources. [Pi MCP](https://github.com/earendil-works/pi/blob/main/packages/coding-agent/docs/mcp.md) has separate user and trusted project discovery. Do not promise arbitrary external project MCP files or bypass trust.
- [OMP settings](https://github.com/can1357/oh-my-pi/blob/main/docs/settings.md) give named profiles their own directories and ignore the default-profile directory override. Report actual paths and preserve them on clean.
- [DSH composition](https://github.com/deepseek-ai/deepseek-harness/blob/master/apps/cli/reference/README.md) replaces a targeted row's complete configuration. Verify unrelated fields survive the effective patch. Reject an overlay when this cannot be guaranteed. Avoid a general plugin graph engine.
- Record host versions and observed behavior in smoke results. Disable unwanted discovery using public toggles where available. Disclose unavoidable shared resources, project files and native overrides in `show`.

## 7. Rust CLI and launcher

The full CLI design below extends the [M1.1 command surface](#m11--one-native-pi-profile).

```text
pryce
pryce init [profile] [--host <host>] [--no-input] [--starter]
pryce show [profile] [--project <path>]
pryce apply [profile] [--project <path>] [--dry-run] [--install]
pryce apply <profile> --restore [--dry-run]
pryce clean [profile] [--dry-run]
pryce clean <profile> --project <path> [--dry-run]
```

Provide `--version`, machine-readable `--json` management output and `--config-dir <path>`. Keep host arguments separate from Pryce options. `--restore` applies to one Profile and cannot install tools or select a project.

On Unix, the named symlink dispatches by `argv[0]` and hands off with `exec`. On Windows use a hardlink or a managed copy refreshed by apply, preserve `OsString` arguments and inherit the console while waiting for exit. Resolve supported npm shims to the runtime and script at apply time. Do not invoke `cmd.exe` to interpret a shim.

Read the locator, spec and selected overlay. Only the referenced secret store and required native credential metadata may be inspected for binding checks. No source TOML resolution, Git, asset scan, installation or external connectivity check. Only configured proxy probes may use the network. Set `PRYCE_PROFILE`, preserve host arguments and standard streams, and send pre-handoff errors to stderr only.

### Production budget

Enforce the ceiling from the first Rust commit, including platform-specific P0 modules. Keep tests outside production modules and isolate optional observation. Publish the count in Linux CI. Reduce scope before exceeding the limit.

| Responsibilities under `src/` | Target LOC | Hard ceiling |
| --- | ---: | ---: |
| `main`, `cli`, `config`, `resolve`, `assets`, `paths` | 1,750 | 2,250 |
| `tools`, `proxy`, `apply`, `launch` including recovery | 1,000 | 1,200 |
| `hosts/` including shared dispatch, Pi ≤450, OMP ≤550, DSH ≤550 | 1,250 | 1,550 |
| **P0 total** | **4,000** | **5,000** |

Allow `serde`, `toml`, `serde_json`, `serde_yaml_ng` and optionally `dirs` and `windows-sys`. Keep async runtimes, HTTP clients, databases, template engines, watchers, plugin systems, self-updaters and `sysinfo` out of P0.

## 8. Playbooks and T3 Code

Follow the [configuration Skill standard](SKILLS.md) for commercial agents and surrounding tools. Each tool contributes one passive Playbook. The two shared Skills handle inspection, manual guidance and rechecks. Use the repository Markdown files directly today. The planned global manifest selects reusable content.

Each Playbook has a base `*.md` and optional sibling `*.local.md`. Match sections by stable `## <rule-id>` headings. A matching local section replaces its base, a new section appends, `SKIP` opts out and untouched sections remain in force. There are no Profile or project Playbook layers. Local text cannot expand permissions.

- [`env-audit`](../library/skills/env-audit/SKILL.md) reads selected settings without sourcing scripts, executing plugins or writing files. Return a redacted report with `PASS`, `DIFF`, `MISSING`, `UNKNOWN` or `SKIP` per check.
- [`configure-env`](../library/skills/configure-env/SKILL.md) turns findings into concrete setup instructions. Explain common steps once and list each target's exceptions and verification steps.
- The [T3 Code Playbook](../library/playbooks/orchestrators/t3-code.md) is guidance-only even when a client can write settings. Compare launcher paths, named non-secret variables and proxy settings against shared expectations and per-instance exceptions. Users make changes in T3 Code. Neither Skill writes T3 settings, restarts services or modifies threads. The [T3 guide](T3_CODE.md) covers both the read-only checks and the separate M1.1 Rust launcher.
- In M2, Codex CLI, Claude Code, AGY, shells, terminal tools, editors and generic proxy checks reuse these Skills. These Playbooks only advise. Preserve logins, history and active sessions. Never manage proxy processes.

Any separately proposed write-capable workflow falls outside this standard. It requires prior user approval of the exact diff, a fresh input check, backup and verification. Stop on drift and recover only the approved changes.

## 9. Optional observation

Build `observe` separately, disabled by default, with 1,500–2,000 LOC and optional `sysinfo`. Enabling the feature does not turn on recording. The P0 launch path stays independent.

- **Lifecycle** — With recording enabled, inherit stdio without a PTY or interception, forward signals and preserve exit status. Write an active marker with run ID, PID and process start identity, then a private local exit record with run ID, Profile, host, cwd, start, end and exit status under `runs/`. Treat missing exits or reused PIDs as uncertain. Windows waiting alone does not enable recording.
- **`pryce ps`** — Group processes by `PRYCE_PROFILE`, parent relationships and markers. Use `/proc` on Linux/WSL2 and `sysinfo` on macOS/Windows. Report cwd, uptime, CPU, RAM and suspected orphans. Only native evidence establishes `waiting_approval` or `idle`. Otherwise report running or unknown. Never kill processes.
- **`pryce stats --since 7d`** — Read structured native usage events for managed agents. Optionally include local Codex and Claude Code logs and processes. Report provider, model, project, tokens, errors and measurable retry or context signals. Unknown formats degrade per source to `unknown`. Never store chat bodies, invent prices or infer unused tool costs without evidence. The `session-retro` Skill consumes sanitized summaries.

## 10. Architecture invariants

1. Only Pi, OMP and DSH have Rust host adapters.
2. A Profile is the only runnable identity.
3. Six configuration layers and two Playbook content layers are sufficient.
4. Apply compiles. Launch resolves only published state and bounded runtime inputs.
5. Project switches never rewrite shared settings.
6. Hosts own native auth, sessions and databases.
7. Clean removes only matching, tracked, regenerable outputs. Native roots are never deleted.
8. P0 has four subcommands plus bare listing and works without observation.
9. All P0 platforms and adapters share a 5,000 LOC ceiling.
10. Unsupported capabilities are explicit. Never emulate or patch host internals.

## 11. Design Decisions

| Decision | Reason and trade-off | Revisit when |
| --- | --- | --- |
| One multi-call binary with a locator per entry | Custom directories and shell-free launches need a stable first lookup. Moving files requires reapplying. | A target platform cannot identify the invoked entry reliably |
| Compile per Profile and retain one snapshot | Fast launches and bounded recovery cost a separate publish step. `show` makes pending changes visible. | Interruption tests reveal unrecoverable mixed state |
| Keep bindings atomic and let hosts own login | Some conflicting accounts require distinct Profiles. This avoids silently selecting an existing login. | A host exposes a stronger public isolation mechanism |
| Explicit external tool directory and optional upstream install | Avoid ambiguous global installs at the cost of one setup step. | Onboarding evidence warrants another opt-in discovery method |
| Repository-owned starter content with an editable manifest | Fresh machines work offline. Updating existing local copies remains deliberate. | Starter size materially affects distribution |
| Share two Skills across tool-specific Playbooks | A single read-only check can explain differences across many instances while users retain control of settings. | Checks cannot distinguish missing evidence from real differences |
| Linux/WSL2 first, portable paths now | Delay native platform verification until v0.4 while preserving standard defaults and overrides. | Daily use changes or an early portability test fails |
| Independent optional observation | Commercial logs can change independently of Profile support and platform delivery. | A reader cannot be maintained within the separate budget |

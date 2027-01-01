# Pryce design

[Getting started](../README.md) · [Configuration](CONFIG.md) · [T3 Code](T3_CODE.md) · [Roadmap](ROADMAP.md) · [Artwork](ART.md) · [Predecessor lessons](LESSONS_AND_HARVEST.md)

The Linux/WSL2 Pi launcher supports [six-layer configuration](#5-six-layer-configuration), named accounts, [registered project overlays](#6-project-overlays-and-host-capabilities), [proxy selection](#proxy-resolution-and-performance) and [opt-in installation](#4-external-tools-and-installation). M1.5 adds [Profile diagnostics](#profile-reporting) and [recovery](#safe-publication-and-recovery) to the earlier [offline Starter](#onboarding-and-asset-delivery), passive assets and limited model compatibility. Section 8's read-only Markdown checks are available independently. See the [roadmap](ROADMAP.md) for verification by milestone.

## M1.1 · One native Pi Profile

M1.1 established four commands for one explicitly named Profile per operation on Linux/WSL2. At that stage, bare `pryce` displayed help.

```text
pryce init pi-work --host pi [--no-input]
pryce show pi-work
pryce apply pi-work [--dry-run]
pryce clean pi-work [--dry-run]
```

- Accept `--config-dir <path>` before or after the subcommand. Follow the Linux/WSL2 [directory defaults, precedence and path resolution](#platform-defaults). Allow top-level L2 `data_dir`, `tools_dir` and `bin_dir`. `init` fills in missing `config.toml`, `config.local.toml`, `.gitignore` and `profiles/pi-work.toml`. The Profile contains only `host = "pi"`. Reject unsupported configuration fields.
- Resolve an explicit `[hosts.pi]` `executable` first. An invalid override is an error. Without an override, check only `<tools_dir>/pi/current/bin/pi`. `show` separately reports source configuration, published state and the executable. `show` and both dry runs write nothing.
- Publish `<bin_dir>/pi-work` as a symlink to Pryce. Its adjacent `.pi-work.pryce.json` locator has `version`, `profile` and `spec`. The `spec` value points to the absolute `<data_dir>/compiled/profiles/pi-work/launch.json`. Keep the canonical config directory, name and host in `<data_dir>/profiles/pi-work/owner.json` across cleanup.
- Locate the named symlink before resolving its target. For invocation by name, use `PATH` only to locate the launcher. Use its absolute path for T3 Code. The launcher uses the published paths without loading a shell startup file or relying on caller-supplied Pryce variables. Hand off to Pi with Unix `exec`, preserving the caller's arguments, working directory and streams. Set `PRYCE_PROFILE=pi-work` and `PI_CODING_AGENT_DIR=<data_dir>/roots/pi-work` for Pi.
- Leave an identical publication untouched. For a changed publication or interruption, clean with the original config and paths before applying again. Clean before moving directories. `clean` removes only matching, registered artifacts and preserves the owner record, user replacements, roots (including login, history and preferences), tools and configuration.

The [native walkthrough](CONFIG.md#start-with-one-native-profile) uses this command surface. M1.2 adds `--project <path>` to `show`, `apply` and `clean`, as well as environment and account settings. M1.3 adds `apply --install` and optional proxy settings. Publications without proxy settings retain inherited behavior and remain compatible.

## 1. Scope and Acceptance Criteria

Pryce lets a developer use the same isolated agent Profile from a terminal and T3 Code. `apply` compiles configuration and assets ahead of time. Each native host owns its login, sessions and databases.

| Responsibility | Delivery | Boundary |
| --- | --- | --- |
| P0 managed Profiles | One Rust binary for `pi`, `omp` and `dsh`, with layered configuration and multi-call launchers | Four subcommands, 7,000 production Rust LOC target, 8,000 hard ceiling across all platforms |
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

No bundled host binaries, Node or Bun. No custom package manager, immutable release store, grant database, clone identity engine or binary hash pinning. No host source patches, simulated host configuration parser, `HOME` spoofing at host handoff, shell wrapper generator, background watcher or proxy daemon. Multiplexers and editor bridges remain separate tools. [Lessons & Harvest](LESSONS_AND_HARVEST.md) records why.

## 2. From Input to Result

```text
Global + Profile + registered project inputs
  → show / apply --dry-run   resolve layers, check bindings, compare with disk
  → apply [--install]       compile and publish per Profile, optionally install missing Pi
  → launcher + locator      find the compiled Profile and its project index
  → launch                  select overlay, bind credentials, resolve proxy, exec/spawn
  → native host             own OAuth, preferences, history and sessions

Global Playbook selection + local target list
  → env-audit               read only, produce one combined diff
  → configure-env           explain shared fixes and per-target exceptions
  → env-audit               recheck after the user changes settings
```

The second workflow is independent. `pryce apply` never changes T3 settings or restarts a service. A failed T3 audit cannot prevent local Profile use.

### Profile reporting

Bare `pryce` and `pryce show` join source names and validated active registrations for the selected config. The list is sorted and deduplicated and handles scan failures separately from row issues. It skips project and sensitive reads, probes and subprocesses.

Named `show` compares the effective non-secret plan and owned outputs with the publication. Compare managed fields by value and selected assets by content, ignoring source formatting and unrelated native edits. Report source validity, publication, readiness and recovery independently. Report invalid source and missing output together when both are known. A missing executable, credential or recovery snapshot can coexist with a `current` plan and overlay. Treat damaged, replaced or foreign output as a failed inspection. A damaged live publication blocks the undo suggestion even with a saved snapshot. A move from verified old paths is `outdated` and calls for clean using the original registration, followed by apply. Report field sources, available project match details and first executable `PATH` entry shadowing. Offer verified native Pi login and manual version commands without running Pi.

After a publication inspection error, check only permitted source semantics and skip credential and native file reads and proxy probes. Unconfirmed ownership also blocks project and snapshot inspection. Known managed native row or project overlay conflicts block proxy probing and make recovery uncertain. A missing managed Pi row may still be recoverable if the target passes restore preflight. Given trustworthy source, project, ownership and publication checks, named `show` probes the effective static proxy independently of other readiness issues. It checks binding conflicts for accounts known to participate even when credentials are unreadable. It leaves the availability of unknown optional credentials undecided. Installation or reuse, publication and post-publication cleanup each report their own outcomes under the applicable locks. [Report formats and remedies](CONFIG.md#inspect-a-profile-and-sign-in).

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
  assets/                     Skill, Rule and Prompt source files
  playbooks/                  base Markdown + optional *.local.md
<data_dir>/
  tools/pi/current/          external Pi installation (default tool location)
  profiles/<name>/            ownership and coordination across apply and clean
  compiled/
    profiles/<name>/          LaunchSpec, owned outputs and project index
    projects/<id>/<name>/     process-scoped overlays
    assets/                   Profile asset copies by generation
    backups/last/<name>/      previous managed state for this Profile (M1.5)
  roots/<name>/               native runtime where the host supports relocation
  runs/                       optional P1 records
<bin_dir>/
  pi-work                     launcher pointing to pryce
  .pi-work.pryce.json         locator for that launcher
```

### Finding the first LaunchSpec

`apply` writes a small, non-secret locator beside each generated launcher. It identifies the Profile, format version and absolute spec path. Resolve the invoked path before following the final symlink. For a bare launcher name, locate the invoked entry via the caller's `PATH`. This lookup never selects a host binary. T3 uses the absolute launcher path on its server.

The spec holds resolved paths and takes precedence over management directory variables inherited at launch. M1.2 also stores the non-secret base plan and the project index. The launcher locates a needed `secrets.toml` through the owning config directory. Fail on a missing, mismatched or unreadable locator, incomplete publication or unsupported spec version. Never search other data roots for a same-named Profile. Clean before moving the launcher or tools, then apply from the new paths.

Check ownership separately for the launcher and the persistent identity. Reserve a Profile name in the data directory for its canonical config directory and host. Keep that small ownership record outside disposable outputs across clean. Refuse a different owner before touching outputs, backups or native state. A new bin directory resolves only a launcher collision. Use a distinct Profile name or independent data directory for conflicting identities. When the host owns its named profile path independently, require a distinct native name as well. Never silently adopt an existing login.

### Safe publication and recovery

Apply publishes effective changes at fixed paths. Apply, restore and clean take the per-Profile write lock and recheck after waiting. Launch validates the locator, owner, spec and selected overlay under a shared lock through process handoff. An incomplete publication blocks launch. For user commands, see [recovery and republishing](CONFIG.md#recover-and-republish).

If Profile-wide clean encounters a conflicting or unverifiable overlay, it reports the absolute path and returns nonzero. When other outputs match, clean can remove them and retain the project records needed to retry. Move the reported overlay aside and repeat the same named clean. Dry run checks the same conflicts without writes.

M1.4 compiles the selected base assets and mirrors their config-relative layout. Register and stage copies by generation before switching the launch spec. Launch validates their expected contents and file identities under the Profile lock, then passes paths from the publication. Keep the latest two successful asset generations for Pi reads after handoff. A later asset publication makes older copies eligible for cleanup. Pruning and Profile-wide clean remove only registered matching files, check identity and bytes and preserve replacements. A conflicting or unverifiable entry requires separate resolution before its record can be discarded. See [asset capacity and cleanup](CONFIG.md#asset-capacity-and-cleanup).

Mark the new publication as published before attempting to prune the oldest generation. If pruning then fails, return nonzero with the active publication status, failed path and remedy. Keep the new publication active and retain the expired generation's registration and any conflicting entries. `show` reports pending cleanup separately. A same-input retry can finish pruning with the publication still current. Before a later write, apply, restore and project unregistration use the retained generations for preflight, snapshots and rollback. Dry run checks eligible cleanup paths without changing files or records. The v1 publication format still supports existing Profiles without managed assets.

M1.5 uses `owner.json` as the authority. A substantive modification upgrades a healthy v1 owner to v2. Reading, launching, previewing and identical apply preserve a healthy v1 record. Launch specs, locators and overlays keep their v1 layout. Older Pryce versions cannot manage v2 owners. A v1 interruption without known intent uses the original safe clean path.

- Before changing outputs, record the operation intent and an immutable before-state under `compiled/backups/last/<name>/` (or `.before-<token>.json` in `profiles/<name>/` for project unregistration). Record managed values and exact absence, generated content and receipts. Verify ownership, paths, transaction identity, file identity and contents. Leave native roots, authentication, user preferences and sessions outside the snapshot. Preview and execution share preflight for file identities and per-record 256 KiB limits, including receipts and merged native content.
- Before a confirmed commit, an ordinary apply failure attempts to restore the immediate before-state and preserves the previous undo target. When directory sync fails after rename, reread under lock and retain both sides if durability remains uncertain. After confirmed commit, the immediate before-state becomes the single undo target. An identical apply leaves it untouched. Project-only publication can rotate it.
- Interrupted apply or restore takes priority over voluntary undo. Recovery uses the immediate target and preserves any older snapshot files without making them eligible on retry. An interrupted first apply removes only provably owned new outputs and managed rows. A completed voluntary undo consumes its target. Recovery merges unrelated native edits, stops on ambiguous state or replacements, and uses no credentials, installation or proxy calls.
- Full clean withdraws recovery eligibility before its first deletion. If ownership is trusted and all managed outputs are verified absent, full clean still resets a published registration to idle. A missing registration is a no-op. If no outputs match and there are replacements or absence cannot be verified, refuse the reset and preserve the evidence and eligibility. The preview reports revocation, projects and native state preservation for the all-absent reset and leaves eligibility intact. Successful project unregistration invalidates a snapshot containing that registration even if the backup file remains. An unregistration preview reports revocation only after preflight succeeds and only for a snapshot covering that registration. An interruption in either cleanup operation can only resume that operation. Clean never deletes native roots or follows a launcher symlink to delete its target.

### Onboarding and asset delivery

`init` writes a minimal native Profile, configuration files and ignore rules for local overrides, secrets, projects and host state. It fills in missing files and preserves existing ones. The planned interactive onboarding asks at most three questions about host selection, proxy and Starter assets. No Git initialization is required.

The repository's `library/` supplies reusable passive content. The binary embeds two Skills and the T3 Code Playbook. `init --starter` copies missing files into the config tree and seeds their `[common]` selection only when creating `config.toml`. It suggests entries when the manifest already exists. The binary can scaffold and publish Starter assets without a checkout or fetch. [Starter walkthrough](CONFIG.md#start-with-the-offline-starter).

## 4. External tools and installation

Pi lookup checks the explicit L2 executable override or `<tools_dir>/pi/current/bin/pi` only. It never scans global npm, Bun or system installations. An invalid explicit override fails and an existing usable Pi is reused. Launcher and runtime discovery on `PATH` are independent of Pi lookup.

Only an explicit `apply --install` can install Pi. When a fresh installation is needed, `<tools_dir>/pi` must be outside `<data_dir>/roots`, `<data_dir>/compiled` and `<data_dir>/profiles`, including each tree root and every descendant. This protects slots for the Profile lock, ownership record, launch spec and project `overlay.json`. Check the installation target and publication paths for collisions. A `bin_dir` at `<tools_dir>/pi` can hold a launcher such as `pi-work` as a sibling of `current`. A launcher named `current` there conflicts with the install target. A launcher named `pi` in `tools_dir` conflicts with the tool directory.

Check overlaps at the actual destinations. A shared parent, including `tools_dir = data_dir`, is valid when the tool subtree and publication destinations are separate. Before publishing assets, reject a generation path that overlaps the tool subtree, the Pi executable or its canonical target, or the config asset or Playbook source tree.

Reuse preflight for preview and apply. An initial path conflict reports the conflicting paths and points to `tools_dir` or `bin_dir` before creating directories, running npm, probing proxies or publishing. Under the exclusive Profile lock, reload configuration and revalidate ownership, paths and publication state. Under the lock on `<tools_dir>/pi`, check again for a usable Pi and refuse an occupied unusable `current`, including dangling links.

Run npm against the official registry with `--global --ignore-scripts`, a private staging prefix on the same filesystem, isolated HOME, working directory, cache and separate empty user and global npm configs. Disable audit and funding messages. Build a minimal installer environment with runtime `PATH` and the L1–L2 proxy policy. Check that the staged executable is usable and resolves inside the staged installation, then publish `current` without replacement before publishing the Profile. A failed installation leaves no newly published tool or launcher. A successful repair can leave an existing Profile current, as the tool and publication have separate readiness checks. Profile cleanup and recovery preserve tools and native roots. See [Install Pi with Pryce](CONFIG.md#install-pi-with-pryce).

## 5. Six-layer configuration

Pi model selection, local accounts, non-secret environment settings, proxy selection and passive assets use the layer order below.

A **Profile** is the only runnable identity. Resolution is layer-first. Within one layer, more specific selectors apply later. There is no inheritance DSL or implicit built-in global layer.

| Order | Source | Selectors in order |
| --- | --- | --- |
| L1 Global base | `config.toml` | `common` → `hosts.<host>` |
| L2 Global local | `config.local.toml` | `common` → `hosts.<host>` |
| L3 Profile base | `profiles/<name>.toml` | `settings` |
| L4 Profile local | `profiles/<name>.local.toml` | `settings` |
| L5 Project shared | `<project>/.pryce.toml` | `common` → `hosts.<host>` → `profiles.<name>` |
| L6 Project local | `projects/<project-id>.toml` | `common` → `hosts.<host>` → `profiles.<name>` |

Later selections replace earlier ones. Catalog, account and proxy maps merge by name, with complete replacement of each named entry. A model list replaces its predecessor, including an empty list. A delta removes first, then appends unique IDs in order. If no list has appeared, the delta starts from the default selected so far, or an empty list. Reject overlap between `remove` and `add`. Report selection and binding sources without credential values. Reject unknown keys and wrong types. Treat whitespace-only native JSON as empty, and report malformed nonempty JSON when required for a managed operation.

### Models, accounts and roles

See the [six-file example](CONFIG.md#configure-two-providers) for two providers, an optional route and a project model selection.

- L1–L4 define `[models.<alias>]` with native `id` and `account`. L2/L4 bind `[accounts.<name>]` as one unit. Enabled accounts require distinct Pi provider IDs, compared without regard to case. Actual row delivery reserves an explicit provider ID for its original account name, provider, mode, protocol, endpoint and source reference across clean. Rotate credential values at the same source, or choose a new ID when changing a delivered binding.
- `model` selects the default and `models` limits enabled aliases. If the list is absent, enable only the default. An explicit list must contain that default. With no default, let Pi choose the initial model and use native auth. Pi also handles subsequent model switches and session restores.
- A default explicit binding needs a usable credential. At apply, omit an optional account without a key and its routes from the plan. That omission skips native auth conflict checks for the account and preserves only any prior ownership. If an already published route loses its key, stop launch for this Profile until the credential is restored or apply omits the route. Unused catalog entries do not need keys.
- L5/L6 can select `model`. Validate every applicable model selector against the enabled aliases and the base default's account before taking the last selection. Include the layer and selector in an error. L6 also permits limited proxy selection. OMP and DSH role assignments are planned in M2.
- For explicit `openai-completions` accounts, model entries may set `reasoning`, `thinkingLevelMap` and restricted `compat` fields. Enabled aliases for the same provider and model ID must agree on their definitions. Projects select existing aliases. See [the supported compatibility fields](CONFIG.md#set-pi-model-compatibility).

### Credentials and environment

`native` uses the named Pi provider and its native login. Its account definition accepts only `provider` and `mode` in L2 and L4. Explicit `env` names a source variable, and `secret` names a top-level string in a regular, user-owned `0600` `secrets.toml`. Check file identity on open and reject symlinks and FIFOs. Both explicit modes require `openai-completions`, a custom provider ID outside Pi's built-in catalog, and a plain HTTP(S) endpoint without userinfo, query or fragment. Pryce checks explicit references during management and resolves them again at launch. Credential values stay out of arguments, compiled files, diagnostics and T3 setting proposals.

Check same-provider native auth conflicts for participating explicit accounts at apply and launch by inspecting relevant keys in `auth.json`. Saved Pi credentials take precedence over model-file keys, so Pryce refuses a conflicting binding and leaves auth intact. Apply and restore change managed rows under `models.json` → `providers`. Preserve other rows and reject altered rows, existing unowned rows and provider IDs that conflict by case. An actual native row delivery reserves its explicit binding even if the rest of publication fails. Refuse a native-to-explicit change that would make the previous publication unrestorable with that ID and recommend a new ID. Restore rechecks the target binding. Pure native Profiles without managed history leave model and auth files unread. [Provider conflicts and remedies](CONFIG.md#recover-and-republish) · [Pi credential order](https://github.com/earendil-works/pi/blob/main/packages/coding-agent/docs/models.md).

L2 `[env]` and top-level `unset_env` set shared non-secret values and removals. L4 overrides by variable name. Reject a name set and removed in one layer. Protect credentials, endpoints, host identity, proxy controls, `PATH`, `PRYCE_*` and `T3_*`. Resolve named sources before clearing inherited explicit key source variables and `PRYCE_PI_KEY_*` references. Clear the source variable of an optional account even when its routes were omitted. Inject a distinct stable internal variable for each available published binding. The managed row uses Pi's `$NAME` reference syntax. Preserve terminal and transport variables and unrelated parent environment. Apply proxy rules separately. These settings affect launched processes, with T3 provider settings managed separately.

### Proxy resolution and performance

- Define named proxies only in L2/L4. Select through L1–L4, then L6 (defined name or `off` only). Launch accepts a highest-priority `PRYCE_PROXY=<name|off|inherit>` and consumes it before handoff. Installation resolves L1–L2 only. With no selection, use `inherit` to retain the caller's proxy variables.
- Try static candidates in order, then the configured helper. Pi and npm accept named HTTP `host:port` URLs. SOCKS5 can be TCP-probed for reporting and is unsupported for use. `off` and an explicit `on_down = "direct"` fallback clear the proxy variables and Node flag. A named proxy replaces inherited values and bypasses with its own policy. Default to failure when proxies are unreachable. Invalid input, unsupported protocol, helper errors and an exhausted resolution budget cannot trigger direct fallback.
- Helpers use an absolute program or argv array, no shell, empty inherited environment, closed stdin and discarded stderr. Bound output, require a successful exit and a single valid endpoint, and terminate the helper process group at the deadline. Budget up to 100 ms per static or helper endpoint probe including DNS, 500 ms per helper and 1 s overall. Keep diagnostics free of endpoints, credentials, helper arguments and raw child output.
- With trusted inputs and a verifiable publication or confirmed unpublished state, named `show` can report static TCP reachability and timing for the effective proxy. A valid L6 project selection takes precedence. An untried helper is pending only within the total budget. Budget exhaustion reports an error. TCP alone cannot verify forwarding, authentication or provider traffic. Listing and dry runs skip probing. Plain apply never resolves a route at runtime. See the [proxy example](CONFIG.md#choose-a-proxy).
- Measure warm dispatch separately from proxy probing, helper execution and complete launch latency. See [performance acceptance](ROADMAP.md#m13--handle-network-setup-and-installation).

### Asset selection

`skills`, `prompts` and `rules` follow the model selectors in L1–L4 and support replacement lists and removal/addition deltas. A category absent from the effective plan keeps Pi's native behavior. An explicit Skill or Prompt selection disables discovery for that category and supplies the published paths, including zero paths for an empty list. Rules append system prompts in list order while Pi still loads its native `AGENTS.md` instructions. `playbooks` is a global `[common]` selection in L1/L2 and follows the two Markdown content layers in section 8. [Pi asset capability table](CONFIG.md#pi-asset-capabilities).

## 6. Project overlays and host capabilities

### Registration and invalidation

1. `apply <profile> --project .` registers the exact canonical project root for that Profile. The compiled launch spec indexes its full path and stable ID, computed as FNV-1a 64 over the canonical path bytes and rendered as 16 lowercase hexadecimal digits. Check for a different path using the same ID. Store the per-project overlay at `compiled/projects/<id>/<profile>/overlay.json` under the data directory. `show --project .` can preview the ID and nearest match before registration. The project repository is untouched.
2. Match the canonical working directory or its nearest registered ancestor by complete path components. A nested registration wins. With no match, use the base Profile. Never discover a new project from an unregistered file at launch. No Git call or asset source scan is needed.
3. Tag overlays with the published base generation. Changes to the effective base plan or selected asset bytes invalidate dependent overlays. A project apply compiles against the freshly resolved base and can republish that base in the same operation. With an unchanged base, reapplying just one project refreshes only its overlay. A stale or missing closest overlay blocks launch even when a registered parent has a current overlay. The recovery command safely quotes the published binary, data and config directories, Profile and exact project root. A conflicting overlay instead calls for moving the reported absolute file path aside before retrying.
4. Source edits take effect only after apply. `show` and apply dry run inspect pending L1–L6 changes. The launcher reads the last published plan without rescanning source files. Reapply at the project root after edits. `clean <profile> --project .` unregisters that exact root and removes its matching owned overlay, revealing any parent on the next launch. On conflict, clean and its preview report the absolute file path and preserve the overlay and registration. After a move, unregister the old path by its recorded absolute path even if it no longer exists, then register the new one.
5. An overlay can change Pi's initial `--provider` and `--model` choice within the same account, select a previously defined proxy or `off` from L6, and narrow each explicitly enabled Skill, Prompt or Rule selection. Validate every applicable L5/L6 selector against the base, including delta IDs. Projects cannot supply resource paths or text, commands, Playbooks, MCP, account definitions or model compatibility fields. Launch leaves shared files untouched. Concurrent projects share the native root and login of their Profile. Use separate Profiles for independent native identities.

### Host capability matrix

The matrix includes planned M2 host features. Test selection, addition, replacement, removal and empty-list reset separately per field and host. Reject unsupported project operations at apply time. A Profile may support fields unavailable to projects.

| Capability | Pi (M1) | OMP (M2) | DSH (M2) |
| --- | --- | --- | --- |
| Native isolation | `PI_CODING_AGENT_DIR` | `OMP_PROFILE`, native named directory | `DSH_HOME` |
| Models | Native defaults or initial CLI selection, managed explicit rows in `models.json` with limited per-model compatibility | `config.yml` model roles and `models.yml` | Provider rows in one supported `cordis.patch.yml` template |
| Roles | Reject | `modelRoles` including plan and task | Only roles verified in the template |
| Resources | Published Skills, Prompts and appended Rules alongside native `AGENTS.md` and MCP | Skills and native MCP, verify `RULES.md` for task agents | Skills, instructions and MCP entries verified for the selected template |
| Project delivery | Explicit model and resource arguments | Process-only `--config` | Independent `--patch` with complete affected rows |

- Pi owns MCP discovery and trust. A trusted project's `mcp.json` can replace a user server of the same name. Pryce never edits native MCP files or grants trust. User-configured native servers are outside Pryce's isolation guarantees. [Pi CLI](https://github.com/earendil-works/pi/blob/main/packages/coding-agent/docs/cli.md) · [Pi MCP](https://github.com/earendil-works/pi/blob/main/packages/coding-agent/docs/mcp.md).
- [OMP settings](https://github.com/can1357/oh-my-pi/blob/main/docs/settings.md) give named profiles their own directories and ignore the default-profile directory override. Report actual paths and preserve them on clean.
- [DSH composition](https://github.com/deepseek-ai/deepseek-harness/blob/master/apps/cli/reference/README.md) replaces a targeted row's complete configuration. Verify unrelated fields survive the effective patch. Reject an overlay when this cannot be guaranteed. Avoid a general plugin graph engine.
- Record host versions and observed behavior in smoke results. Disable unwanted discovery using public toggles where available. Disclose unavoidable shared resources, project files and native overrides in `show`.

## 7. Rust CLI and launcher

The M1.5 CLI extends the [M1.1 command surface](#m11--one-native-pi-profile).

```text
pryce
pryce init <profile> --host pi [--no-input] [--starter]
pryce show
pryce show <profile> [--project <path>]
pryce apply <profile> [--project <path>] [--dry-run] [--install]
pryce apply <profile> --restore [--dry-run]
pryce clean <profile> [--project <path>] [--dry-run]
```

Management output accepts `--json` once before or after the subcommand and supports `--config-dir <path>`. `--help` and `--version` retain independent text output. Launcher arguments pass through host dispatch without management option parsing. `--restore` applies to one Profile and cannot install tools or select a project. Batch writes and interactive onboarding remain future work.

On Unix, the named symlink dispatches by `argv[0]` and hands off with `exec`. On Windows use a hardlink or a managed copy refreshed by apply, preserve `OsString` arguments and inherit the console while waiting for exit. Resolve supported npm shims to the runtime and script at apply time. Do not invoke `cmd.exe` to interpret a shim.

Read the locator, spec and selected overlay. For published Pi bindings, launch checks relevant native auth metadata, the expected managed model rows and the required credential references. Launch needs no source TOML resolution, Git, asset source scan or installation. Network checks are limited to configured proxy probes and helper execution. Set `PRYCE_PROFILE` and `PI_CODING_AGENT_DIR`, preserve working directory, standard streams and exit status, and send pre-handoff errors to stderr only. Before `--`, reject `--agent-dir` for every launcher and `--provider`, `--model`, `--models` and `--api-key` for published model selection. Forward the remaining caller arguments as given, including T3 transport and session arguments.

### Production budget

P0 production Rust has a **7,000-line target** and an **8,000-line hard ceiling** across all supported platforms. **M1.5 has a 7,750-line stage ceiling with review at 6,200 lines.** Host sublimits are 450 lines for Pi and 550 each for OMP and DSH. Optional P1 observation has its own budget.

Review production code reductions before M2. Reserving 1,700 lines of the P0 ceiling for later hosts and platforms would require freeing up 1,450 lines from the M1.5 ceiling.

Count every physical Rust line under `src/` once, including untracked files, blank lines, comments and platform-specific modules. Assign each whole file to one reporting group and independently count all production Rust. A missed or duplicate file, scan failure, inconsistent sum or breach of an applicable hard ceiling fails the check. Use `bash scripts/check-p0-lines.sh` as the shared local and Linux CI entry point.

The script reports commands, configuration and paths (including report rendering) and the Profile lifecycle (including diagnostics, recovery, tools and proxies) without separate caps for those groups. The [M1.4 record](ROADMAP.md#m14--load-assets-and-check-t3-code-settings) preserves the historical breakdown and ceiling. Keep tests outside production modules and count production behavior in the Rust budget.

Allow `serde`, `toml`, `serde_json`, `serde_yaml_ng` and optionally `dirs` and `windows-sys`. Keep async runtimes, HTTP clients, databases, template engines, watchers, plugin systems, self-updaters and `sysinfo` out of P0.

## 8. Playbooks and T3 Code

Follow the [configuration Skill standard](SKILLS.md) for commercial agents and surrounding tools. Each tool contributes one passive Playbook. The two shared Skills handle inspection, manual guidance and rechecks. Use the repository Markdown files directly or select reusable content in the global manifest. The two published Starter Skills reference selected Playbooks relative to their own copies.

Each Playbook has a base `*.md` and optional sibling `*.local.md`. Match sections by stable `## <rule-id>` headings. A matching local section replaces its base, a new section appends, `SKIP` opts out and untouched sections remain in force. Playbook layers are global. Local text cannot expand permissions. The client controls tool access.

- [`env-audit`](../library/skills/env-audit/SKILL.md) reads selected settings without sourcing scripts, executing plugins or writing files. Return a redacted report with `PASS`, `DIFF`, `MISSING`, `UNKNOWN` or `SKIP` per check.
- [`configure-env`](../library/skills/configure-env/SKILL.md) turns findings into concrete setup instructions. Explain common steps once and list each target's exceptions and verification steps.
- The [T3 Code Playbook](../library/playbooks/orchestrators/t3-code.md) is guidance-only even when a client can write settings. Compare launcher paths, named non-secret variables and proxy settings against shared expectations and per-instance exceptions. Users make changes in T3 Code. Neither Skill writes T3 settings, restarts services or modifies threads. The [T3 guide](T3_CODE.md) covers the launcher and independent read-only checks.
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
9. All P0 platforms and adapters share an 8,000 LOC ceiling. M1.5 has a 7,750 LOC stage ceiling with review at 6,200 LOC.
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

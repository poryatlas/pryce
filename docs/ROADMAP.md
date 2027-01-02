# Pryce roadmap

[Getting started](../README.md) · [Design](DESIGN.md) · [Configuration](CONFIG.md) · [T3 Code](T3_CODE.md) · [Artwork](ART.md)

## Development status

No tagged release yet. The four management commands support Linux/WSL2 Pi Profiles with six-layer configuration, named accounts, non-secret environment settings, registered projects, proxy selection and opt-in Pi installation. The repository includes [CLI tests](../tests/cli.rs), a [Linux CI workflow](../.github/workflows/ci.yml), the design, [predecessor lessons](LESSONS_AND_HARVEST.md), artwork and configuration examples.

M1.4 adds the offline Starter, passive assets and limited Pi model compatibility. The Markdown Skills and the T3 Code Playbook also work independently of the binary. The [M1.4 record](#m14--load-assets-and-check-t3-code-settings) lists targeted offline regression tests, WSL2 host checks and the synthetic settings exercise.

M1.5 is merged on `main` ([PR #1](https://github.com/poryatlas/pryce/pull/1), `2e2d9e8`), adding Profile listing, diagnostics and single-Profile recovery. Local offline checks, isolated WSL2 x86_64 runs and remote Linux CI ([Run #53159166761](https://github.com/poryatlas/pryce/actions/runs/53159166761)) passed. [M1.5 verification record](#m15--diagnose-recover-and-release).

## Platform strategy

Linux and WSL2 are the daily targets through v0.3. Keep path handling, argument passing and record formats portable from M1. Schedule native macOS and Windows parity for v0.4. [Path defaults and overrides](DESIGN.md#platform-defaults) apply from the first implementation of each platform.

| Target | Start | Evidence required |
| --- | --- | --- |
| Linux x86_64 and aarch64 | v0.1 | Record architecture per build, test and live run. Verify XDG paths, Unix dispatch, private permissions and custom directories. |
| WSL2 | v0.1 | Test separately in a real distribution, including shell-free T3 RPC, proxy fallback and Windows entries shadowing Linux launchers. |
| macOS arm64, x64 best effort | v0.4 | Apple Silicon host runs, Application Support defaults, custom paths and Homebrew conflicts. |
| Native Windows x64 | v0.4 | Real Windows Terminal and T3 runs, roaming config, local data, launcher refresh and ACL checks. |

## Current goals

| Version | User outcome | Status |
| --- | --- | --- |
| v0.1 · M1 | Use Pi Profiles daily from a terminal and T3 Code, with read-only checks and setup guidance for multiple providers | M1.1–M1.5 merged on `main` (PR #1); local offline, isolated WSL2 x86_64 and remote Linux CI passed; native Linux and ARM64 execution pending. |
| v0.2 · M2 | Reuse the configuration and global asset library with OMP and DSH | Next, starting with the pre-M2 P0 production Rust reduction |
| v0.3 · P1 | Opt into lifecycle tracking, process inspection and usage summaries | Planned after M2 |
| v0.4 · M4 | Move the same base configuration to native macOS and Windows | Planned after M2, scheduled after v0.3, independent of optional readers |
| v1.0 | Install a verified standalone release with stable configuration and recovery instructions | Planned after P0 parity |

### v0.1 · M1 · Daily Pi use on Linux and WSL2

Ship in five testable steps. Each step retains the previous checks. Protect native state from the first write. Start Linux CI and count production Rust from the first Rust commit. The full P0 target is 7,000 production Rust LOC with a hard ceiling of 8,000, including later platform support. M1.5 has a 7,750-line stage ceiling with review at 6,200 lines. [Production budget](DESIGN.md#production-budget).

#### M1.1 · Launch a single native Profile

- [x] Initialize the Rust crate, help, version reporting, CLI tests and Linux CI with a production line limit.
- [x] Add named `init`, `show`, `apply` and `clean`, external Pi lookup, the Unix launcher and its locator. Support read-only previews, identical apply without rewrites, and clean followed by apply for changed or interrupted publications. See the [M1.1 design](DESIGN.md#m11--one-native-pi-profile).
- [x] **Offline** — Verify custom config, data, tools and bin paths together, zero-write previews, both launch forms without shell initialization, and argv, cwd, stdio and exit status with a fake host. Verify clean after three first-publication interruption cases, preserving native state. [Pi launcher integration tests](../tests/pi_launcher.rs).
- [x] **WSL2 terminal** — Run the first Profile walkthrough on WSL2 x86_64 with Rust stable 1.101.0 and externally installed Pi 1.10.0. `pi-work --version` succeeds by name and absolute path. `--list-models` completes with no models available without credentials. `clean` preserves the native root. [First Profile walkthrough](CONFIG.md#start-with-one-native-profile).
- [x] **WSL2 direct Pi RPC** — Pi 1.10.0 with `--mode rpc --no-session --offline` replies successfully to `get_state` and `get_available_models`. Stderr contains only the no-model warning.
- [x] **WSL2 T3 discovery and fresh RPC** — On WSL2 x86_64, T3 Code 0.1.18 used the absolute `pi-work` path to launch Pi 1.12.0 through Pryce. The isolated run discovered one test model and streamed the expected reply on the first attempt in a fresh native Pi RPC session using a loopback-only endpoint. `pryce clean` preserved session history. [T3 Code live check](T3_CODE.md#use-the-pi-launcher).
- [ ] **Native Linux** — Record native host verification separately.
- [x] **Remote CI** — Passed on GitHub Actions Linux CI for [PR #1](https://github.com/poryatlas/pryce/pull/1) and `main` ([Run #53159166761](https://github.com/poryatlas/pryce/actions/runs/53159166761), `2e2d9e8`).

#### M1.2 · Isolate accounts and concurrent projects

- **Implemented** — Resolve six layers with provenance, local accounts and non-secret environment settings. Pi native mode keeps native auth, and explicit mode supports custom `openai-completions` providers. Register projects by exact root and select the nearest registration at launch. Reapply stale overlays after a base change, and unregister projects individually. [Configuration walkthrough](CONFIG.md#m12-layered-configuration).
- **Offline coverage** — Synthetic fixtures cover precedence, auth conflicts, missing required and optional keys, reserved environment names, argument forwarding, nested matches, stale overlays and exact unregistration. Record integrated offline results separately. [M1.2 Pi launcher tests](../tests/pi_launcher.rs).
- **WSL2 x86_64 direct Pi RPC** — Two projects shared the `pi-work` native root and made concurrent RPC requests through external Pi 1.12.0 with different initial models. A fixed-reply endpoint on loopback in an isolated network verified synthetic authentication and both expected replies. Shared files stayed unchanged during launch, and `clean` preserved native state. The run used no real credentials or cloud models.
- **WSL2 x86_64 T3 Code discovery and fresh RPC** — An independent private T3 Code 0.1.18 instance launched Pi 1.12.0 through `pi-work`. Pryce generated the model file for a synthetic `mode = "secret"` binding. T3 reported `ready` and `authenticated`, found one concrete model and received the expected fixed streaming reply to the first request in a fresh Pi RPC session. Clean preserved one session history file and the native model file. The test ports were closed. The run used an isolated loopback endpoint and left user provider settings untouched. [T3 Code live check](T3_CODE.md#managed-models-and-projects).
- **WSL2 M1.1 publication compatibility** — After replacing the Pryce binary, existing M1.1 launchers ran by name and absolute path. Repeated apply preserved bytes and metadata. Clean preserved native state.
- **Pending verification** — Native Linux, native ARM64 execution and remote CI.

#### M1.3 · Handle network setup and installation

- **Scope** — Ordered HTTP proxy selection with bounded optional helpers, local project and one-shot overrides, static TCP reporting and explicit direct fallback within budget. `apply --install` reuses usable tools and protects the `roots`, `compiled` and `profiles` trees from fresh installation. Preview and apply share preflight, and apply rechecks under the Profile and tool locks. If publication inspection fails, `show` limits configuration validation to the sources. [Proxy configuration](CONFIG.md#choose-a-proxy) · [Installation](CONFIG.md#install-pi-with-pryce) · [Recovery](CONFIG.md#recover-and-republish).
- **Offline coverage** — Synthetic fixtures, loopback TCP and fake npm cover ordered fallback, budget exhaustion, unsupported SOCKS5, helper isolation, read-only previews, protected paths, legal nesting, lock rechecks, existing tool reuse and source-only checks after publication inspection fails. In a targeted recheck, preview and apply rejected an installation under a project overlay slot without creating state, invoking npm or publishing. A non-conflicting launcher beside `current` published, ran and cleaned successfully, preserving the tool and root.
- **WSL2 x86_64 terminal** — With Rust 1.101.0 and external Pi 1.12.0, the isolated first-Profile walkthrough exercised custom directories, read-only previews, current publication on repeat apply, and launcher invocation by name and absolute path. Clean removed the publication and left Pi ready.
- **WSL2 x86_64 live installation** — With Node.js 22.22.1 and npm 9.2.0, `apply --install` installed `@earendil-works/pi-coding-agent` from the official npm registry through a configured proxy. The install preview, launcher version check and install retry passed. Cleanup preserved the tool and synthetic native root.
- **WSL2 x86_64 Pi model traffic** — A named loopback HTTP proxy received an absolute-form plain HTTP model request with synthetic authorization from Pi 1.12.0. The launcher handoff and fixed RPC reply matched expectations.
- **WSL2 x86_64 direct Pi RPC** — Two concurrent Pi 1.12.0 sessions used distinct project models on one native root. Both authenticated requests received the expected loopback replies. The shared model file stayed unchanged and cleanup preserved native state.
- **WSL2 x86_64 T3 Code RPC** — A private T3 Code 0.1.18 instance launched Pi 1.12.0 through the candidate launcher. T3 reported `ready` and `authenticated`, discovered one model configured with a synthetic secret binding and received the expected streaming reply on the first request in a fresh native Pi RPC session. Clean preserved the model file and one history file. The test ports were closed.
- **Pending verification** — Independent native Linux verification, ARM64 execution, remote CI, HTTPS CONNECT for Pi model traffic and external cloud model traffic.
- **Historical Rust count** — M1.3 measured 4,059 production lines across commands, configuration and paths (1,407), the Profile lifecycle (2,206) and Pi (446). [Current production budget](DESIGN.md#production-budget).

Local timing on WSL2 x86_64 used a release-mode build, a fake host and loopback probes. After 24 warmup samples per group, dispatch used 1,000 pairs and other comparisons used 150 pairs. The direct helper used 150 samples. The table reports nearest-rank percentiles of subprocess wall time. Each paired difference subtracts the adjacent baseline wall time from the scenario wall time. These estimates are specific to the test machine and fixture.

| Scenario | Wall time p50 / p95 (ms) | Baseline and wall time p50 / p95 (ms) | Paired difference p50 / p95 (ms) |
| --- | ---: | --- | ---: |
| Dispatch with proxy `off` | 2.125 / 2.510 | Direct fake host (0.655 / 0.832) | 1.464 / 1.779 |
| Explicit account with proxy `off` | 2.311 / 2.591 | Native auth with the same environment (2.108 / 2.433) | 0.183 / 0.464 |
| One reachable static TCP candidate | 2.274 / 2.655 | Proxy `off` (2.167 / 2.494) | 0.120 / 0.446 |
| Switch to the next candidate after a refused connection | 2.249 / 2.660 | One reachable static TCP candidate (2.207 / 2.501) | 0.043 / 0.319 |
| All static candidates refused, launch stops | 1.812 / 2.150 | Successful dispatch with proxy `off` (2.190 / 2.484) | -0.363 / -0.075 |
| Helper run directly | 2.969 / 3.998 | — | — |
| Launch with helper followed by TCP probe | 7.051 / 7.939 | One reachable static TCP candidate (2.475 / 3.061) | 4.618 / 5.171 |
| End-to-end explicit account, helper, probe and fake host | 7.355 / 7.884 | Direct fake host with scenario environment (0.757 / 1.003) | 6.603 / 7.036 |

#### M1.4 · Load assets and check T3 Code settings

- **Scope** — `init --starter` scaffolds the offline Starter. Apply publishes selected Skills, Prompts, Rules and Playbooks. Registered projects can narrow authorized passive resources. Explicit `openai-completions` models have limited per-model compatibility options. Pi controls native MCP and project trust. [Starter](CONFIG.md#start-with-the-offline-starter) · [Pi asset capabilities](CONFIG.md#pi-asset-capabilities).
- **Targeted offline checks** — All 18 M1.4 launcher regressions passed. They cover Starter and manifest preservation, path and selection validation, capacity, project authorization, model compatibility, default discovery, previous asset retention, conflicting destinations, and cleanup retries after a new publication becomes active. The capacity check covered the exact text limit, oversize single and combined sources, an unsafe source, and `show` with a damaged publication. A separate compatibility check reused an M1.3 v1 publication and project overlay with an asset-free plan and synthetic environment. The candidate launched by name and absolute path. `show` and repeated apply left the fixture bytes and metadata unchanged. [Asset capacity and cleanup](CONFIG.md#asset-capacity-and-cleanup).
- **Standalone Pi probes** — Pi 1.12.0 RPC in an isolated environment loaded explicitly selected Skills and Prompts with discovery disabled. Appended Rules coexisted with native and project `AGENTS.md`. A harmless native stdio MCP tool responded. Pi skipped untrusted project MCP and a trusted project replaced a same-named user server. With model-level `supportsStore = false` and `maxTokensField = "max_tokens"`, loopback requests included `max_tokens` and omitted `store` and `max_completion_tokens`. Mapping `medium` to `high` sent `reasoning_effort = "high"`. The probes launched Pi directly.
- **WSL2 x86_64 Starter and managed assets** — A copied Pryce binary scaffolded Starter without a checkout. Repeating init restored a missing file and kept the edited Skill and manifest selections. Two projects launched through Pryce with external Pi 1.12.0 and distinct selections. Loopback RPC verified Prompt expansion, ordered managed Rules alongside native and project `AGENTS.md`, Skill delivery and explicit empty Skill selection, and relative resolution of the published Starter Playbook. A harmless native stdio MCP tool was called and returned its result. The untrusted project MCP configuration stayed inactive. The customized model sent `max_tokens` and `reasoning_effort = "high"` and omitted `store` and `max_completion_tokens`. Loss of the optional credential blocked launch before RPC. Reapplying omitted that route without substituting another account and left the old project overlay stale. Clean preserved native state, including MCP files.
- **WSL2 x86_64 concurrent Pi RPC and HTTP proxy** — A separate concurrent run used two project models on one native root with matching synthetic authentication and fixed loopback replies. Shared `models.json` bytes and metadata stayed unchanged and clean preserved the root. A separate named loopback HTTP proxy check saw an absolute-form model request with the expected synthetic authorization, and the launcher returned the expected Pi RPC reply.
- **WSL2 x86_64 T3 Code RPC** — An isolated T3 Code 0.1.18 instance launched Pi 1.12.0 through the candidate, reported `ready` and `authenticated`, discovered one synthetic model and received the expected loopback reply on the first request in a fresh native RPC session. Clean removed the publication and preserved the model file and native session history. Test ports were closed. This run checked discovery, RPC and cleanup. The direct Pi check above exercised assets. [T3 Code live check](T3_CODE.md#managed-models-and-projects).
- **Synthetic T3 settings** — Two rounds with the repository Skills and Playbook checked a managed launcher, two other providers and one excluded instance. The first round grouped the missing pager and conflicting lowercase proxy into one manual checklist. The second resolved both findings, kept the editor exception, retained `UNKNOWN` for the hidden Node flag and kept the excluded instance at `SKIP`. File and directory inventories, metadata and file hashes were identical before and after both rounds in the writable fixture. [Reproduce the two rounds](T3_CODE.md#one-check-across-multiple-instances).
- **Rust budget** — Commands, configuration and paths measured 1,866 lines, the Profile lifecycle 2,584 and the Pi adapter 428. The total was 4,878 against the 5,000-line M1.4 stage ceiling. Pi stayed within its 450-line limit. [Production budget](DESIGN.md#production-budget).
- **Verification limits** — The M1.4 checks here used synthetic bindings and loopback endpoints. The network install result belongs to M1.3. Real credentials, external cloud models, HTTPS CONNECT for Pi model traffic, independent native Linux, ARM execution and remote CI were outside the recorded M1.4 checks. The offline results report the targeted regressions and compatibility check.

#### M1.5 · Diagnose, recover and release

- **Scope** — Read-only listing and named diagnostics, versioned JSON on success and failure, explicit install or reuse results, and single-step undo or interruption recovery for one Profile. [Reports and native login](CONFIG.md#inspect-a-profile-and-sign-in) · [Recovery walkthrough](CONFIG.md#recover-and-republish).
- **Local offline checks** — `git diff --check`, the Pory Atlas documentation and icon check, `cargo fmt --check` and strict Clippy passed. All 216 tests passed across 6 CLI tests and 210 launcher and lifecycle tests. Separate fault injection passed 10 publication and recovery checks, 3 cleanup checks and one rollback after an expired asset generation was pruned and a pre-commit I/O error followed. The fixtures injected process interruptions and directory sync errors. Power loss was outside the test scope.
- **WSL2 x86_64 terminal and v1 compatibility** — External Pi 1.12.0 launched by name and absolute path in the isolated walkthrough. Identical apply left the publication untouched. Undo restored the previous publication, and clean kept synthetic session history. A healthy M1.4 v1 publication retained its bytes and file identities through preview, repeat apply and both launch forms. A substantive change upgraded the owner to v2, restore kept v2, and the M1.4 binary refused to manage the upgraded owner.
- **WSL2 x86_64 Pi and T3 RPC** — Separate Pi 1.12.0 runs exercised concurrent project models on one native root, a named loopback HTTP proxy, Starter assets and native MCP. A private T3 Code 0.1.18 instance used the absolute launcher, discovered one synthetic model and got the expected loopback reply on the first request of a fresh Pi RPC session. Clean kept native history and the test listeners were closed.
- **WSL2 x86_64 live installation, HTTPS proxy and PATH checks** — With Node.js 22.22.1 and npm 9.2.0, the candidate passed `apply --install` from the official npm registry through a configured proxy, version verification, idempotent tool reuse on retry, and cleanup preserving the tool and synthetic native root. A separate loopback proxy check verified a real `CONNECT` tunnel and `TLSv1.3` handshake for Pi 1.12.0 model traffic with synthetic authorization. A separate WSL2 `PATH` check verified the `path_shadowed` warning, absolute-path launch bypass, and clean recovery after reordering `PATH`.
- **WSL2 x86_64 live cloud smoke test** — In an isolated temporary directory with no caller proxy or API key environment variables, the candidate launched Pi 1.12.0 through a configured HTTP proxy to a live OpenAI cloud endpoint in both explicit `openai-completions` (`mode = "secret"` with `thinkingLevelMap` and `--no-tools`) and native Pi (`mode = "native"` with default tools enabled) modes. Both received the expected reply without plaintext credential leaks in outputs or `models.json`, and undo and clean preserved the resulting native session files and isolated native auth before temporary test files were destroyed.
- **Local performance** — A release build on WSL2 x86_64 used a fake host, loopback probes and paired subprocess timings. Native dispatch added an estimated 1.591 ms p50 and 2.032 ms p95 over direct fake-host invocation across 1,000 warm pairs. The explicit account, helper and TCP scenario added 6.737 ms p50 and 7.116 ms p95 over its direct baseline across 150 pairs.
- **Rust budget** — The independent count matched the group sum of 7,749 production lines. Commands, configuration and paths used 2,418 lines, the Profile lifecycle used 4,883 and Pi used 448 of its 450. The total is 1 line below the M1.5 ceiling, 749 above the P0 advisory target and 251 below the P0 hard ceiling. [Production budget](DESIGN.md#production-budget).
- **Remote Linux CI** — [PR #1](https://github.com/poryatlas/pryce/pull/1) ([Run #53156370650](https://github.com/poryatlas/pryce/actions/runs/53156370650)) and `main` merge commit `2e2d9e8` ([Run #53159166761](https://github.com/poryatlas/pryce/actions/runs/53159166761)) passed `scripts/check-p0-lines.sh`, `cargo fmt --check`, strict Clippy and all 216 tests on `ubuntu-latest`.
- **Verification limits** — The ARM64 Linux all-target cross-check passed. Independent native non-WSL2 Linux and ARM64 runtime execution were outside this verification.

### v0.2 · M2 · Three hosts and the shared library

Review reductions in production Rust before adding host adapters. Reserving 1,700 lines for later hosts and platforms would require a reduction of 1,449 lines from the measured M1.5 total. [P0 budget](DESIGN.md#production-budget).

1. **OMP** — Verify native named profiles, actual state paths, `models.yml`, model roles, task instructions, MCP and process-only `--config` overlays.
2. **DSH** — Verify `DSH_HOME`, one supported `cordis.patch.yml` template, sub-agent roles and MCP. Compare effective configuration for independent `--patch` files, including preservation of unrelated fields within replaced rows.
3. **Library** — Reuse the M1 audit and guidance Skills with Playbooks for Codex CLI, Claude Code, AGY, zsh, tmux, rex, Neovim and generic proxy checks. Expand the starter with reusable Skills, Rules and Prompts. Test a binary-only installation with no source checkout, a removed manifest entry, existing user edits and local Markdown overrides.

**Exit gate** — Record golden fixtures and Linux/WSL2 live checks per host. Repeat concurrent A/B isolation, credential conflicts, shared asset filtering, unsupported operations and safe cleanup for each. For each new tool, exercise its Playbook with both shared Skills on synthetic settings. Verify a read-only audit, actionable manual guidance and a recheck that distinguishes corrected fields from unobservable ones. Confirm zero commercial or T3 Rust adapters and the P0 ceiling.

### v0.3 · P1 · Optional observation

- **P1.1** — Opt-in wait-and-record wrapper. Verify terminal and T3 RPC/ACP streams, signals, exit codes, interrupted records and direct Unix `exec` with recording off.
- **P1.2** — Read-only `ps`, process trees, resource use, suspected orphans and explicit native approval signals. Never kill processes or infer approvals from CPU activity.
- **P1.3** — `stats` and `session-retro` use sanitized event summaries for model, project and Profile usage, errors and measurable inefficiency signals. Add optional local Codex and Claude Code process and log readers independently.

**Exit gate** — Test builds with and without `observe`, keep P1 within its separate 1,500–2,000 LOC budget and verify P0 works alone. Do not store chat bodies or invent prices. Unsupported log formats return `unknown` per source. Reader coverage cannot block P0 platform delivery.

### v0.4 · M4 · Native platforms and migration

- **Windows** — Refresh hardlinks or managed copies across volumes, resolve supported npm/Bun shims without `cmd.exe`, handle long paths, PowerShell proxy helpers and private ACLs. Verify native T3 launch. Check Job Object and Ctrl-C behavior separately for the optional wrapper.
- **macOS** — Verify Apple Silicon builds, native paths, Homebrew conflicts, proxy setup, terminal and T3 launches. Test optional process inspection with `sysinfo` on both platforms.
- **Migration** — Add platform Playbooks and `docs/MIGRATION.md`. Clone the same base config, run `init` to identify missing local bindings and tools, then repeat `show → apply → launch → clean` on each platform without moving native credentials.

**Exit gate** — Run Linux, macOS and Windows CI plus real WSL2 and native host checks. Report P0 and optional observation results separately. Verify the total P0 budget again.

### v1.0 · Stable distribution

Publish standalone Linux x64/arm64, macOS arm64 and Windows x64 binaries with checksums and versioned passive assets. Verify clean installs, upgrades, recovery and Bash, Zsh, Fish and PowerShell completions. Document schema v1 compatibility and release procedures in `docs/RELEASE.md`. Include the [MIT License](../LICENSE) and check [artwork credits](credits.md#reuse) for any distributed assets. Publish the Pory Atlas entry after release verification.

## Under consideration

- Hidden-input setup for local secrets if manual editing becomes a recurring problem.
- Explicit external connectivity testing via `show --live` if local reachability proves insufficient.
- Homebrew, Scoop or WinGet distribution after the standalone release is stable.
- Revisit an explicit `run` command only if real orchestrators cannot use an absolute launcher path. It remains outside the four-command P0 contract.

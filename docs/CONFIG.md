# Configuring Pryce

Pryce manages named Pi Profiles on Linux and WSL2 with a usable `/proc`. Each Profile has its own native root. You can use Pi's native defaults, or configure named accounts, project selections, proxies and passive assets. [Development status](ROADMAP.md#development-status).

## Start with one native Profile

The temporary HOME and fresh configuration are for a smoke test without a login. Use your usual HOME and persistent config, data and launcher directories for daily use and sign-in.

1. Start at the repository root with Git, stable Rust and Cargo (edition 2024). Use an existing Pi or [install one explicitly](#install-pi-with-pryce). Run these blocks in order in the same shell and stop at any error. Build Pryce before selecting a temporary HOME so Cargo can use your existing toolchain.

   ```sh
   cargo build --locked --target-dir target
   pryce_bin="$PWD/target/debug/pryce"
   demo=$(mktemp -d)
   demo=$(cd "$demo" && pwd -P)
   mkdir "$demo/home"

   demo_pryce() {
       env -u PRYCE_CONFIG_DIR -u PRYCE_DATA_DIR HOME="$demo/home" \
           XDG_CONFIG_HOME="$demo/home/.config" XDG_DATA_HOME="$demo/home/.local/share" \
           "$pryce_bin" --config-dir "$demo/config" "$@"
   }

   demo_pryce init pi-work --host pi --no-input
   ```

   `init` creates only missing `config.toml`, `config.local.toml`, `.gitignore` and `profiles/pi-work.toml`. The Profile file contains only `host = "pi"`. Use the generated files in this fresh directory.

2. Open the newly scaffolded `"$demo/config/config.local.toml"` in an editor and set these top-level keys. The `~/` path uses the temporary HOME selected above.

   ```toml
   data_dir = "../data"
   tools_dir = "../tools"
   bin_dir = "~/bin"
   ```

   For an existing Pi, point the expected tool entry at its absolute executable path. Keep Pi's runtime on `PATH` if needed. `ln -sT` fails if the destination already exists. For a fresh install, skip this block and follow [Install Pi with Pryce](#install-pi-with-pryce), then return to step 3.

   ```sh
   printf '%s' 'Absolute path to your installed Pi executable: '
   IFS= read -r pi_executable
   mkdir -p "$demo/tools/pi/current/bin"
   test -f "$pi_executable" && test -x "$pi_executable" &&
       ln -sT -- "$pi_executable" "$demo/tools/pi/current/bin/pi"
   ```

3. List Profiles, inspect `pi-work`, then preview and publish it. The second apply with identical resolved inputs leaves the published files unchanged.

   ```sh
   demo_pryce show
   demo_pryce show pi-work
   demo_pryce apply pi-work --dry-run
   demo_pryce apply pi-work
   demo_pryce apply pi-work
   demo_pryce show pi-work --json
   ```

4. Run Pi's version check through the absolute launcher path and then by name. Both commands start with an empty environment and supply only the temporary HOME and the runtime's `PATH`.

   ```sh
   launcher="$demo/home/bin/pi-work"
   env -i HOME="$demo/home" PATH="$PATH" "$launcher" --version
   env -i HOME="$demo/home" PATH="$demo/home/bin:$PATH" pi-work --version
   ```

   Pryce hands off to Pi via Unix `exec` with `PRYCE_PROFILE=pi-work` and `PI_CODING_AGENT_DIR` set to `"$demo/data/roots/pi-work"`. An unauthenticated `--list-models` check can complete with no models available. Use a persistent Profile for [native sign-in](#inspect-a-profile-and-sign-in) and [T3 Code](T3_CODE.md#use-the-pi-launcher).

5. When finished with the launcher, preview and clean using the original configuration. Check that the publication is gone and any native state you created is still in the Pi root.

   ```sh
   demo_pryce clean pi-work --dry-run
   demo_pryce clean pi-work
   demo_pryce show pi-work
   ```

## M1.1 configuration and recovery

- `init`, `apply` and `clean` require a Profile name. All management commands accept `--config-dir <path>` before or after the subcommand. Config lookup follows `--config-dir`, `PRYCE_CONFIG_DIR`, then `$XDG_CONFIG_HOME/pryce` or `~/.config/pryce`. `--help` and `--version` work without a Profile.
- For data, `PRYCE_DATA_DIR` takes precedence over top-level `data_dir` in L2 `config.local.toml`. The default is `$XDG_DATA_HOME/pryce` or `~/.local/share/pryce`. `tools_dir` and `bin_dir` in the same local file default to `<data_dir>/tools` and `~/.local/bin`. Keep local configuration out of Git.
- Relative `--config-dir`, `PRYCE_CONFIG_DIR` and `PRYCE_DATA_DIR` paths start from the management command's working directory. For example, `--config-dir ./cfg` and `PRYCE_DATA_DIR=./data` select sibling directories when used from the same working directory. Relative `data_dir`, `tools_dir`, `bin_dir` and `[hosts.pi] executable` paths in `config.local.toml` start from the configuration directory. `~` expands using `HOME` in either case.
- Use real directory components throughout the config path and paths to Pryce-managed directories, including data and launcher directories. Symlink components in those paths are rejected. The external Pi executable entry may be a symlink.
- To use Pi directly, add `[hosts.pi]` to `config.local.toml` and set `executable` to the path of the installed program. If that override is invalid, fix or remove it. With the override absent, Pryce checks only `<tools_dir>/pi/current/bin/pi`. Launcher lookup uses `PATH`, and `apply --install` uses it to find npm and Node. Host lookup never scans `PATH` or global installations for Pi.
- `apply` publishes `<bin_dir>/pi-work` as a symlink to Pryce. The adjacent `.pi-work.pryce.json` holds `version`, `profile` and `spec`. `spec` is the absolute path to `<data_dir>/compiled/profiles/pi-work/launch.json`. The persistent `<data_dir>/profiles/pi-work/owner.json` records the canonical config directory, Profile name and host.
- Preview with `apply --dry-run` or `clean --dry-run` before changing publication. Both previews and `show` are read-only. [Publication and recovery steps](#recover-and-republish).

### Inspect a Profile and sign in

Run `pryce` or `pryce show` to list source Profiles and active registrations belonging to the selected config directory, sorted by name and deduplicated. The list skips local companion files and idle records with no source. An empty list succeeds. Scan errors are reported separately from issues with individual Profiles. Listing skips project, credential and native file reads, network probes and subprocesses.

`pryce show pi-work` checks source configuration, publication, runtime readiness and recovery separately. Use `apply --dry-run` for a changed plan or a new publication. If published paths have moved, `show` reports `outdated` and directs you to clean the original registration before applying with the new paths. A damaged publication, such as one with a missing locator, can report `unknown` even with a saved snapshot. Follow the output repair or clean remedy before applying again. Missing Pi, credential failures and unreadable snapshots can be reported separately while an unchanged plan or project overlay stays `current`.

Unchecked fields can report `not_checked`. When publication inspection fails, Pryce checks available source semantics and skips credential and native file reads and proxy probes. An ownership error also stops project and recovery checks. With trusted inputs and outputs, a binding conflict for a known participating account can still be reported if credentials are unreadable. Unreadable optional credentials remain unknown. If the launcher is shadowed on `PATH`, use the reported absolute path or fix `PATH` order.

For native login, use your usual HOME and persistent paths. Run the login command from named `show` when it can verify the native Pi entry. That command sets `PI_CODING_AGENT_DIR` to the managed root and runs the absolute Pi executable. Enter `/login` in Pi. The report can also provide a separate command to check the Pi version manually. Diagnostics never run Pi. After publishing, use the Profile launcher for daily work.

Add `--json` once before or after the subcommand, for example `pryce --json show` or `pryce show pi-work --json`. Management commands emit one JSON object to stdout with empty stderr, including on failure. The object contains `schema_version` (currently `1`), `pryce_version`, `command`, `dry_run`, `ok`, `profiles` and `issues`. Listing uses `command = "list"`; listing succeeds (`ok = true`, exit 0) when directory scanning succeeds even if individual Profiles report per-Profile errors in `issues`, so scripts should inspect `issues` as well as `ok`. `profiles` is an array even for a single Profile. Issues carry a stable code, severity and remedy. Exit codes are 0 for success, 1 for a blocker or failed operation, and 2 for invalid arguments with zero writes. Plain `--help` and `--version` remain text.

JSON can include local paths and commands. It excludes credentials, environment values, endpoints, helper arguments, host output, raw inputs and internal records. Named text failures go to stderr.

| Issue code | Remedy |
| --- | --- |
| `invalid_arguments` | Run `pryce --help` for available options and pass a safe Profile name and supported flags. |
| `scan_failed` | Check the configured Profile and data directories and rerun `pryce show`. |
| `config_invalid` | Fix the source configuration, such as an undefined model alias, invalid asset selection, or overlapping `bin_dir` / `config_dir` paths. |
| `config_unreadable` | Use regular, readable source files at the configured paths. |
| `project_invalid` | Check that `--project` names an existing directory with a UTF-8 path, use the original registered project root or a distinct one for an ID collision, or fix the selection. Put project proxy selection in the local L6 file. |
| `project_conflict` | Preserve a conflicting overlay and follow the reported remedy: restore the original registered file and identity when recovery requires the prior file, or leave the path absent when the slot must stay empty. Named `show --json` and project unregistration report the conflicting registered overlay in `project_paths`. During interrupted restore, this field may be absent if preflight fails before the recovery target is reported. |
| `installation_conflict` | Set tool and launcher destinations apart from protected Pryce paths. |
| `installation_failed` | Check npm and the default tool directory. For a global install proxy policy or runtime error, check the global L1/L2 selection, its definition in L2 and the proxy service. |
| `pi_unavailable` | Configure an executable Pi file in `[hosts.pi]` in `config.local.toml`, or place one at `<tools_dir>/pi/current/bin/pi` (or run `apply --install`). |
| `credential_unavailable` | Restore the configured credential source for the reported account. |
| `native_conflict` | Follow the targeted remedy. Privately back up and repair invalid native JSON, preserving an object-valued `providers` field in `models.json` when present. For a missing managed row, follow the clean and apply remedy or use a restore that passes preflight. Back up an edited row before moving only that row aside. For an ambiguous, changed staged, or interrupted-transaction `models.json`, preserve the native and staged files and verify the recorded delivery. Use a distinct ID for a binding or case conflict. |
| `capacity_exceeded` | Reduce selected inputs. If a merged `models.json` would exceed 256 KiB, privately back it up before reducing its contents, or reduce the configured models. |
| `ownership_conflict` | Check the owning directories or select a distinct Profile name. |
| `publication_unchecked` | Set `PRYCE_DATA_DIR` to the original data directory and rerun `show`. |
| `publication_invalid` | Run named `show` with the owning configuration and follow the reported remedy. Move an occupied entry aside before applying, use real directories without symlink components, or restore an original registered output before retrying a blocked recovery. |
| `publication_outdated` | Warning emitted by listing or named `show` when configuration changed since the last apply; run `pryce apply <profile>`. |
| `path_missing` | Warning emitted by named `show` when the published launcher is not on `PATH`; invoke its reported absolute path or add its directory to `PATH`. |
| `path_shadowed` | Warning emitted by named `show` when another `PATH` entry precedes the managed launcher; invoke its reported absolute path or put its directory first on `PATH`. |
| `cleanup_failed` | When cleanup remains pending, move conflicting entries aside and retry apply, restore or clean. When JSON reports `cleanup: "partial"`, matching outputs were already cleaned and recovery eligibility was revoked; move the conflicting entries aside before applying again. |
| `proxy_unavailable` | Check the selected HTTP proxy service and configured candidates. |
| `recovery_unavailable` | When no target is available, check eligibility with read-only `pryce show pi-work`. When a required transaction snapshot is missing or replaced, preserve the native root, ownership record, backups and staged files, restore the original snapshot with its original identity, or use a separate Profile or data directory. |
| `operation_failed` | Review the selected paths and permissions before retrying the command. |

<a name="planned-layered-configuration"></a>

## M1.2 layered configuration

Use your persistent config directory for these examples. If you already use `--config-dir`, pass it to every management command. Run `pryce` from your PATH or substitute the path to the binary you built in the walkthrough. Run `pryce init pi-work --host pi --no-input` first if the Profile is new. Keep existing machine paths and the Pi executable override in L2.

| Layer | File | Settings |
| --- | --- | --- |
| L1 global base | `config.toml` | `[common]`, then `[hosts.pi]` |
| L2 global local | `config.local.toml` | `[common]`, then `[hosts.pi]`, plus local paths and executable |
| L3 Profile base | `profiles/pi-work.toml` | `host = "pi"` and `[settings]` |
| L4 Profile local | `profiles/pi-work.local.toml` | `[settings]` |
| L5 project shared | `<project-root>/.pryce.toml` | `[common]`, then `[hosts.pi]`, then `[profiles.pi-work]` |
| L6 project local | `projects/<project-id>.toml` in the config directory | Same selectors as L5 |

Later layers win even over more specific selectors in earlier layers. L1–L4 accept `[models.<alias>]` catalog entries and `model` and `models` in the selectors above. An alias redefined in a later file replaces its whole entry. A `models = ["work", "fast"]` list replaces the prior list, and `models = []` clears it. For incremental edits, use `models = { remove = ["review"], add = ["fast"] }` with aliases defined in the catalog. Removals run first, additions append unique aliases in order, and the same alias cannot appear in both operations. With a default `model` and no list, only that alias is enabled. An explicit list must include the default. With no default model, Pi chooses its own initial model.

Only L2 and L4 accept `[accounts.<name>]`, `[env]` and top-level `unset_env`. L4 replaces a whole named account and can set or remove individual environment entries. L5 and L6 can select `model` in the project selectors, and L6 can also select a proxy. Every applicable model selection must name an enabled model on the base default's account. The last selection wins after all applicable selections pass validation. If a model selection fails, fix the layer and selector named in the error, even if another selector would override it.

### Configure two providers

These six files show a shared default, a second route and a project override. Substitute model IDs and plain HTTP(S) endpoints from your providers before launching. The example endpoints are placeholders.

**L1 · `config.toml`** defines aliases for three models.

```toml
[models.work]
id = "work-main"
account = "office"

[models.fast]
id = "work-small"
account = "office"

[models.review]
id = "review-main"
account = "lab"
```

**L2 · `config.local.toml`** defines two complete accounts and shared non-secret process values. Add these to your existing file.

```toml
[accounts.office]
provider = "office-gateway"
protocol = "openai-completions"
base_url = "https://office.example.invalid/v1"
mode = "secret"
secret = "office-key"

[accounts.lab]
provider = "lab-gateway"
protocol = "openai-completions"
base_url = "https://lab.example.invalid/v1"
mode = "env"
key_env = "LAB_API_KEY"

[env]
EDITOR = "vim"
PAGER = "less"
```

Create `secrets.toml` in the config directory as a regular file owned by your user with mode `0600`. A symlink is rejected. Add a top-level entry in the form `office-key = "replace-with-your-key"` in your editor and substitute the actual key. Keep the file private and out of Git. Supply `LAB_API_KEY` securely in the environment of both the management command and the launcher to publish and use the lab route. A shell export reaches launches from that shell. For a T3 provider process, use a secure credential source available to that process. [T3 launcher environment](T3_CODE.md#managed-models-and-projects).

**L3 · `profiles/pi-work.toml`** sets the default and enabled aliases.

```toml
host = "pi"

[settings]
model = "work"
models = ["work", "fast", "review"]
```

**L4 · `profiles/pi-work.local.toml`** changes the editor and removes an inherited or shared pager for this Profile.

```toml
unset_env = ["PAGER"]

[env]
EDITOR = "nvim"
```

Use ordinary non-secret values such as `EDITOR` and `PAGER`. Put `unset_env` before TOML tables so it stays top-level, and avoid setting and unsetting the same name in a layer. Reserved names include `PATH`, `HOME`, shell and loader controls, host identity, `PRYCE_*`, `T3_*`, proxy and terminal controls, and names with credential or endpoint markers such as `API_KEY`, `AUTH_TOKEN` or `BASE_URL`. An explicit `key_env` source cannot be set or unset in these tables. Terminal and T3 transport variables pass through. Manage proxy variables with the [proxy selector](#choose-a-proxy).

**L5 · `.pryce.toml`** at the project root selects the smaller model on the same account.

```toml
[profiles.pi-work]
model = "fast"
```

**L6 · `projects/<project-id>.toml`** can override that selection locally. Run `pryce show pi-work --project .` at the project root and use the value after `Project ID:` in the filename. Create the `projects/` directory under your config directory if needed. Keep this file local. To try the L5 choice first, leave L6 absent.

```toml
[profiles.pi-work]
model = "work"
```

To use the same project with a second Profile on the lab account, initialize `pi-review` and set its `[settings]` default to `review`. In the project's `.pryce.toml`, keep the `[profiles.pi-work]` block and add the following block. Remove any `[common]` or `[hosts.pi]` model choice that fails validation for either Profile, including in L6. Provide the lab key, then run `pryce apply pi-review --project .` from the project root.

```toml
[profiles.pi-review]
model = "review"
```

### Choose native or explicit authentication

- Keep the scaffolded Profile with just `host = "pi"` and no inherited `model` to let Pi choose its own model and login. To select a model while using Pi's own login, keep the aliases and replace the entire `[accounts.office]` table above with the example below. In L2 and L4, `mode = "native"` accepts only `provider` and `mode`. Remove `protocol`, `base_url`, `key_env` and `secret` when converting an explicit account. Use a provider and model IDs available in your Pi root and sign in through the Profile launcher.
- Explicit `env` and `secret` accounts require `openai-completions`, a distinct custom provider ID and an HTTP(S) base URL without credentials, query or fragment. Keep IDs distinct regardless of letter case. Once Pryce writes the provider's row to `models.json`, that ID stays bound to the account name, mode, protocol, endpoint and source reference across clean and restore. Rotate usable values at the same reference. Use a new ID when changing a delivered binding or when a native-to-explicit change would prevent restoring the previous publication.
- The default explicit account needs a usable credential at apply and launch. At apply, a missing optional key omits that account and its routes from the plan. An omitted account acquires no new provider ownership and Pryce skips its native auth check. You can correct a never-published binding before supplying its key and applying with the same ID. Pryce clears inherited explicit key source variables even for omitted accounts. If a published optional route loses its key, restore the source or apply again to omit it before launching. Pryce preserves account identity in either case. A catalog alias outside the enabled list needs no key.
- `apply` updates Pryce's provider rows under `providers` in the Profile's native `models.json` and preserves other rows. A matching native `auth.json` entry conflicts with an explicit account when its routes are published or launched. Resolve the login conflict through Pi or select an unused custom provider ID. Pryce passes credentials through internal environment references and leaves native auth intact. It keeps credential values out of arguments, plans and diagnostics. [Managed file recovery](#recover-and-republish).
- With a configured model, Pryce sets Pi's initial `--provider` and `--model`. Before `--`, remove caller-supplied `--provider`, `--model`, `--models` and `--api-key` for that launcher. `--agent-dir` conflicts with the Profile root in both native and managed modes. Pi handles model switches and session resumes after startup.

```toml
[accounts.office]
provider = "openai"
mode = "native"
```

### Set Pi model compatibility

For the explicit `openai-completions` office account above, replace `[models.work]` in L1 with this entry if your gateway needs these settings.

```toml
[models.work]
id = "work-main"
account = "office"
reasoning = true
thinkingLevelMap = { medium = "high" }
compat = { supportsStore = false, maxTokensField = "max_tokens" }
```

Use Pi's field spelling. `reasoning` is a boolean and must be `true` to set `thinkingLevelMap`. The example maps Pi's `medium` choice to the request value `high`. In `compat`, `supportsStore` is a boolean and `maxTokensField` accepts `max_tokens` or `max_completion_tokens`. These optional fields apply only to that explicit model. Edit the model entry and reapply to add, replace or remove a setting. Omit all three optional fields from the effective entry to publish the plain `id` row again. Pryce rejects these fields on native accounts and in project selectors. It also rejects arbitrary headers, route overrides and extra authentication fields in the model entry. Enabled aliases resolving to the same provider and model ID must agree on the definition.

### Check what will actually run

At the exact project root, inspect and register the override. Applying with `--project` can also publish pending base changes for this Profile. Start Pi in the project using the absolute launcher path shown by `show`, or use `pi-work` if its launcher directory is on `PATH`.

```sh
pryce show pi-work --project .
pryce apply pi-work --project . --dry-run
pryce apply pi-work --project .
pryce show pi-work --project .
```

Repeat at a second project root with its own model choice to use two projects with one Profile. From a subdirectory, the closest registered ancestor wins, using complete path components. A sibling directory with a similar name matches only if it has its own registration or shares a registered ancestor. With no matching registration, Pryce uses the published base plan. Source edits, including an unregistered `.pryce.toml`, have no effect on launcher dispatch until publication. Pi may still read its own project files.

`show --project .` reports the ID, canonical root, matched registration, overlay status and available selection sources. `current` means the inspected publication matches the resolved plan or overlay. `outdated` calls for reapply, `missing` calls for publication, and `unknown` calls for resolving the reported conflict or inspection error. Source validation and executable readiness are checked separately.

- **Edited project source** — Preview and reapply at that root. Other registrations keep their overlays if the effective base is unchanged.
- **Missing or stale overlay** — Reapply the base or publish it as part of a project apply. An effective base change makes other registered overlays stale. If the closest overlay is stale or missing, run the apply command printed by the launcher. It includes the published Pryce binary, data directory, config directory, Profile and exact project root. Run it as printed, using the configured credential source where needed.
- **Conflicting overlay** — `show`, `apply`, launch and `clean --project` report the absolute path of the conflicting `overlay.json`. Move it to a safe location first, then reapply the project or rerun the intended unregistration. Project clean and its dry run preserve both a conflicting file and its registration.
- **Unregister or move a project** — Run `pryce clean pi-work --project . --dry-run` and `pryce clean pi-work --project .` at the registered root. Unregistration affects that exact root for the named Profile. A parent registration can match again. A successful preview reports `recovery: "would_revoke"` in JSON if the snapshot contains that registration. Only actual unregistration invalidates the snapshot. A refusal or an unmatched root leaves it eligible. After a move, pass the original absolute root to `clean --project` even if the directory no longer exists, then register from the new root. To retain an L6 override, use the new ID reported by `show` as its filename.

### Recover and republish

To try undo before cleaning up the fresh smoke test, create `"$demo/config/profiles/pi-work.local.toml"` with the settings below and run `demo_pryce apply pi-work` again. Use `demo_pryce` for the three recovery commands below. After restoring, remove the temporary local file to bring the sources back in sync with the restored publication.

```toml
[settings]
proxy = "off"
```

For an eligible Profile, inspect the recovery target and affected paths before restoring. Use the original owning config and data paths. If damaged configuration prevents data lookup, supply the original `PRYCE_DATA_DIR` explicitly.

```sh
pryce show pi-work
pryce apply pi-work --restore --dry-run
pryce apply pi-work --restore
```

- **Undo a publication** — Once two different publications have succeeded, restore can undo the latest one, including a project-only publication. An identical apply leaves the target in place. A successful undo consumes it. If restore fails with no target, use `show` to check eligibility. To publish the desired settings instead, edit the sources and preview `apply --dry-run`. Restore preserves source configuration and unrelated native preferences. Align the sources before applying again if you want to keep the restored behavior. Restore takes one name and cannot be combined with `--project` or `--install`.
- **Review the impact** — The preview checks the target and reports launcher, spec and affected project paths. In JSON, `project_paths` lists affected overlays and `asset_paths` lists the affected managed directories when the asset generation changes. `models_path` appears only when managed Pi rows are affected. A proxy-only undo for a native Profile leaves `models.json` alone.
- **Recover an interruption** — For an interrupted M1.5 apply, restore handles that operation and its immediate before-state. If the first apply was interrupted, recovery removes only the new outputs and managed rows it can verify. A retry cannot activate an older snapshot. For an interrupted restore, repeat the same restore. For interrupted cleanup or project unregistration, repeat the original clean command, with its project argument if used. If a required v2 transaction snapshot is missing or replaced, stop safely: preserve the native root, ownership record, backups and staged files, restore the original snapshot with its original identity before retrying, or switch to a separate Profile or data directory. For a v1 interruption without recorded intent, use the original clean and then republish.
- **Resolve conflicts first** — Named `show` runs the same read-only recovery preflight as `apply --restore --dry-run` on trusted publications. A missing managed row can still be recoverable if the target passes preflight. Edited or malformed managed native data, replaced overlays, pending cleanup conflicts and replaced backup assets block recovery even with a saved snapshot. Preserve replacements and back up native files privately before following the specific remedy. Use a new custom ID for an unowned or case-conflicting row, or when changing a delivered binding after undo. The original binding remains reserved across restore. For a different Profile owner, use the owning config, a distinct name or a separate data directory.
- **Preview and clean** — Run `pryce clean pi-work --dry-run`. Before moving published paths, clean with the original paths, then apply at the new paths and re-register projects. Profile-wide clean withdraws restore eligibility and preserves ownership, bindings, backup files, tools, configuration and native `roots/` including logins, preferences and sessions. If some outputs match while a launcher, locator or launch spec was replaced, clean removes matching outputs, resets the registration to idle, reports `cleanup: "partial"` in JSON, and leaves the replacement intact so you can move it aside before applying again. Project overlay or compiled asset conflicts keep cleanup pending until moved aside and retried.
- **Reset a missing publication** — If Pryce can verify the published registration and that all managed outputs are absent, named full clean resets the registration so you can apply again. Preview lists project overlays to be unregistered, notes that native state is kept, and reports `recovery: "would_revoke"` in JSON when a backup is eligible. Only real clean resets the state and reports `cleanup: "cleaned"` on success. A missing registration has nothing to clean. When none of the outputs match and some are replaced or their absence is unverified, clean refuses and retains the files and recovery eligibility. Preview never changes eligibility.
- **Reuse v1 publications** — A healthy v1 Profile can be inspected, launched, previewed and applied again unchanged. The first substantive modification upgrades `owner.json` to v2. The launch spec, locator and overlays stay at v1. Use M1.5 or later to manage an upgraded Profile. Restore leaves its owner record at v2.

## Install Pi with Pryce

`pryce apply pi-work --install` requests a download only when the Profile can be applied, `[hosts.pi] executable` is unset and `<tools_dir>/pi/current` is absent. An existing usable Pi is reused. Put `node` and `npm` on the management process's `PATH`. Use a Node version supported by the upstream Pi package (Node.js 22.19+ for Pi 1.12.0). Pi's launcher also needs Node on its own `PATH`. [Pi prerequisites](https://github.com/earendil-works/pi/blob/v1.12.0/packages/coding-agent/docs/quickstart.md).

For a fresh Profile using the default config directory, run the following. In the temporary walkthrough, use `demo_pryce` in place of `pryce` and skip `init` if already done. Configure a [global proxy](#choose-a-proxy) first if npm needs one.

```sh
pryce init pi-work --host pi --no-input
node --version
npm --version
pryce apply pi-work --install --dry-run
pryce apply pi-work --install
pryce show pi-work
```

Use the absolute launcher path reported by `show` with `--version`. npm downloads `@earendil-works/pi-coding-agent` from `https://registry.npmjs.org/` with lifecycle scripts, audit and funding messages disabled. It uses a private temporary prefix, HOME, working directory, cache and separate empty user and global npm configs. It receives the L1–L2 proxy policy and the runtime `PATH`. Pryce checks that `bin/pi` is executable and belongs to that installation before publishing `current` and proceeding with Profile publication.

For a fresh install, `<tools_dir>/pi` must stay outside `<data_dir>/roots`, `<data_dir>/compiled` and `<data_dir>/profiles`. This protects each tree root and every descendant, including project `overlay.json` slots, ownership records and launch specs. Preflight also checks for overlaps with the installation target and publication paths. With `bin_dir` set to `<tools_dir>/pi`, a launcher such as `pi-work` is a valid sibling of `current`. A launcher named `current` there conflicts with the install target. With `bin_dir` set to `tools_dir`, a launcher named `pi` conflicts with the tool directory.

`tools_dir` and `data_dir` can point to the same directory when the actual destinations are separate. In that layout, `<data_dir>/pi` and `<data_dir>/compiled` are siblings. The same destination checks apply when one directory is nested under the other. [Asset publication paths](#asset-capacity-and-cleanup).

Preview and real apply share a preflight. An initial path conflict stops both before directory creation, npm, proxy probes or publication. Real apply reloads configuration and rechecks ownership, paths and state under the exclusive Profile lock. Under the tool lock it checks for a usable Pi again and verifies that `current` is free if installation is still needed.

- **Invalid override** — Correct `[hosts.pi] executable`, or remove it to use the default tool path.
- **Missing default tool** — With the override unset and `current` absent, preview with `pryce apply pi-work --install --dry-run` and then run `pryce apply pi-work --install`. This also repairs the tool for an already published Profile. Read the install or reuse result separately from publication and follow-up cleanup. Confirm readiness with `pryce show pi-work` and run the reported launcher with `--version`.
- **Incomplete `current` or dangling symlink** — Repair the existing entry to restore a usable `bin/pi`, or move `<tools_dir>/pi/current` aside to let the missing-tool steps install a fresh copy. Pryce refuses to take over an occupied `current`. `clean` preserves tools and native roots.
- **Installation path conflict** — Adjust the reported `tools_dir` or `bin_dir`, then rerun the preview. When an existing publication must move to another path, follow the recovery steps above with the original owning configuration first.
- **Install failed** — Check Node, npm and the global proxy, then retry `apply --install`. A failed installation leaves existing tools and publications intact. If installation succeeded and publication failed, use the publication remedy. The installed tool can be reused.

## Choose a proxy

Define `[proxies.<name>]` only in L2 `config.local.toml` or L4 `profiles/pi-work.local.toml`. L4 replaces the entire same-named definition. Select `proxy` in the same L1–L4 selectors as `model`. L6 may select a defined name or `off` for a registered project. L5 cannot set a proxy. Installer policy comes only from L1–L2, including its proxy definitions. Pi's launch policy includes the Profile and matching project overlay.

For example, add the following to L2. Substitute the HTTP proxy addresses reachable from your Linux or WSL2 system, and merge into any existing `[hosts.pi]` table. This sets the default for Pi launches and isolated installs.

```toml
[hosts.pi]
proxy = "worknet"

[proxies.worknet]
candidates = ["http://127.0.0.1:7890", "http://127.0.0.1:7891"]
no_proxy = "localhost,127.0.0.1,::1"
```

To use a direct connection for a specific project, get its ID with `pryce show pi-work --project .` and add this to its L6 `projects/<project-id>.toml`. Publish from that root with `pryce apply pi-work --project .`. Reapply after editing a proxy selection or definition.

```toml
[profiles.pi-work]
proxy = "off"
```

| Selection | Effect |
| --- | --- |
| Omitted or `inherit` | Keep the caller's proxy variables. An isolated install copies only those proxy variables into its own environment. |
| `off` | Remove upper- and lowercase `HTTP_PROXY`, `HTTPS_PROXY`, `ALL_PROXY`, `NO_PROXY` and `NODE_USE_ENV_PROXY`. |
| Named proxy | Replace inherited proxy variables, apply only the configured `no_proxy`, and set `NODE_USE_ENV_PROXY=1` unless `node_use_env_proxy = false`. |

To override the published choice for just one launch, use `PRYCE_PROXY=off pi-work --version` with the launcher on `PATH`, or substitute its absolute path. A defined name or `inherit` also works. Pryce consumes the variable at launch. It has no effect on `show`, apply or npm installation.

Candidates are tried in listed order. Use `http://host:port` for Pi and npm, with brackets for IPv6. SOCKS5 entries can be TCP-probed and reported as unsupported by these consumers. Named URLs require a port and exclude credentials, paths, queries and fragments. If candidates are unavailable, the default `on_down = "fail"` stops launch or installation. Set `on_down = "direct"` only when direct access is acceptable after all configured endpoints prove unreachable within budget. It clears the same variables as `off`. Invalid configuration, helper failure and unsupported protocol do not authorize direct access.

A definition can also set `resolve_cmd` to a trusted absolute executable path, or an array starting with that path followed by literal arguments. The helper runs only during an actual launch or install after static candidates fail to yield a usable endpoint. It receives no inherited environment or stdin, and must exit successfully and print one valid endpoint on one line. Its stderr is discarded and its output stays out of Pi's protocol streams. Keep credentials out of the helper arguments and endpoint. Limits are 100 ms per TCP probe including DNS for static and helper-provided endpoints, 500 ms for the helper and one second for resolution overall. Exhausting the total budget returns an error and blocks direct fallback during launch or installation.

Named `pryce show pi-work` can check static TCP reachability and report timing when its source, ownership, project and publication checks are trustworthy. A confirmed unpublished Profile is eligible. From a project root, `pryce show pi-work --project .` checks the effective project proxy. A missing Pi executable or credential can appear alongside the proxy result. Known managed row or overlay damage stops probes. An untried helper is marked pending only while the probe budget has time left. Reachability alone cannot verify forwarding, authentication or model traffic. Listing and previews skip all probes. Diagnostics never run a proxy helper, Pi or npm. Plain `apply` publishes without probing. For T3, the proxy and credential environment depends on the [provider process](T3_CODE.md#network-and-process-environment).

## Start with the offline Starter

On Linux or WSL2, put the Pryce binary and Pi's runtime on `PATH` and have an external Pi executable ready. Run in the same shell. This example uses a fresh temporary HOME and config, preinstalled Pi, and no inherited Pryce variables. It can run outside the source checkout.

```sh
starter_dir=$(mktemp -d)
starter_dir=$(cd "$starter_dir" && pwd -P)
mkdir -p "$starter_dir/home" "$starter_dir/data/tools/pi/current/bin"

starter_pryce() {
    env -i HOME="$starter_dir/home" PATH="$PATH" \
        pryce --config-dir "$starter_dir/config" "$@"
}

starter_pryce init pi-work --host pi --no-input --starter
```

Set the following top-level keys in the new `config.local.toml` under `"$starter_dir/config"`.

```toml
data_dir = "../data"
bin_dir = "../bin"
```

Supply the absolute path to your existing Pi executable when prompted. Stop at any error.

```sh
printf '%s' 'Absolute path to your installed Pi executable: '
IFS= read -r pi_executable
test -f "$pi_executable" && test -x "$pi_executable" &&
    ln -sT -- "$pi_executable" "$starter_dir/data/tools/pi/current/bin/pi" &&
    starter_pryce apply pi-work --dry-run &&
    starter_pryce apply pi-work &&
    env -i HOME="$starter_dir/home" PATH="$PATH" "$starter_dir/bin/pi-work" --version
```

On first creation of `config.toml`, Starter selects `env-audit`, `configure-env` and `orchestrators/t3-code` in `[common]`. Both Skills and the Playbook are embedded in Pryce. Scaffolding and publishing the assets need no downloads. For daily use, publish with your usual HOME and persistent paths. Use the absolute launcher path in T3 Code. The launcher locates published assets without caller-supplied Pryce variables.

Rerunning init fills in missing Starter files and preserves edits. Existing `config.toml` stays as written, so a removed selection stays removed even if its file is copied again. To enable Starter in an existing config, merge these entries into the existing `[common]` table and keep any other IDs you still want.

```toml
[common]
skills = ["env-audit", "configure-env"]
playbooks = ["orchestrators/t3-code"]
```

Apply after changing the selection or editing the Playbook. [Try both Skills with synthetic T3 settings](T3_CODE.md#one-check-across-multiple-instances).

The WSL2 x86_64 check used a copied Pryce binary and external Pi 1.12.0. It verified the three Starter files, restoration of a missing file, preservation of edits and manifest selections, and relative Playbook lookup from a published Skill. [M1.4 verification record](ROADMAP.md#m14--load-assets-and-check-t3-code-settings).

## Select assets for a Profile and its projects

Place non-sensitive UTF-8 files under the config directory using these layouts. Use IDs in TOML. Pryce rejects symlinks, non-regular files and paths that escape the expected layout.

| Kind | Source path relative to the config directory |
| --- | --- |
| Skill | `assets/skills/<id>/SKILL.md` |
| Prompt | `assets/prompts/<id>.md` |
| Rule | `assets/rules/<id>.md` |
| Playbook | `playbooks/<category>/<id>.md`, with optional `<id>.local.md` alongside |

For example, create `assets/rules/review-style.md` containing `Summarize findings before proposing changes.` Create `assets/prompts/review.md` containing `Review the active change for regressions and list the tests to run.` With Starter selected in `[common]`, add the following to `profiles/pi-work.toml`. Merge the keys if `[settings]` already exists.

```toml
[settings]
prompts = ["review"]
rules = ["review-style"]
```

The `skills`, `prompts` and `rules` keys follow the same selectors as `model` in L1–L4. Select `playbooks` only under `[common]` in L1/L2. All four fields accept a string array or an `add`/`remove` delta. An array replaces the earlier selection. A delta removes first and then appends new IDs in order. The same ID cannot appear in both operations. For example, after creating `assets/skills/review-notes/SKILL.md`, use `skills = { remove = ["configure-env"], add = ["review-notes"] }` to change the Starter selection.

At a project root, this `.pryce.toml` keeps the published audit Skill and disables the Profile's Prompt selection there. With the example above it inherits the Rule.

```toml
[profiles.pi-work]
skills = ["env-audit"]
prompts = []
```

```sh
pryce show pi-work --project .
pryce apply pi-work --project . --dry-run
pryce apply pi-work --project .
```

A project starts from the Profile selection. L5 and L6 can narrow explicitly enabled Skills, Prompts and Rules. Every applicable selector, including each ID in an `add` or `remove` list, must stay within the enabled base selection even if a later selector would override it. A project can add back a base ID removed by an earlier project selector. Remove the project field from all applicable selectors and reapply the overlay to reset that category to the Profile selection. Project selectors accept IDs only and cannot supply paths, content, commands, Playbooks, MCP, identity or model compatibility fields. Publishing only a project selection leaves the shared publication and native files alone.

### Pi asset capabilities

| Resource | Add, replace or remove | Empty list or disable | Reset to native behavior |
| --- | --- | --- | --- |
| Skills | Select IDs with a list or delta and publish again. Edit selected source files to replace their text. | `skills = []` turns off Pi's automatic Skill discovery and passes no managed Skills. | Remove all applicable `skills` selections and reapply to restore discovery. |
| Prompts | Select IDs with a list or delta and publish again. Edit selected source files to replace their text. | `prompts = []` turns off Pi's automatic Prompt discovery and passes no managed Prompts. | Remove all applicable `prompts` selections and reapply to restore discovery. |
| Rules | Select IDs with a list or delta and publish again. Pi appends their text to the system prompt in list order alongside native `AGENTS.md` instructions. | `rules = []` appends no managed Rules. | Omit the selection for native instructions alone. |
| Playbooks | Use a list or delta in global `[common]`. Edit the base or local Markdown and reapply to publish the text. | `playbooks = []` selects none. A local section containing only `SKIP` disables that rule. | Omit all global selections to publish none. Remove a local section to resume its base rule, if present. |
| MCP | Configure servers in Pi's native `mcp.json`. | Use Pi's controls. | Use Pi's controls. |

Any explicit Skill or Prompt list disables that category's automatic discovery before supplying the selected published paths. Unset categories keep native discovery. Rules leave native `AGENTS.md` discovery in effect. [Skill and Playbook authoring](SKILLS.md).

### Asset capacity and cleanup

`apply` copies only selected base assets into a per-Profile generation. Pi receives published copies, so editing a source takes effect only after another apply. A changed base publication makes older project overlays stale. Reapply each wanted project at its root. If the nearest registered overlay is stale or missing, run the recovery command from the launcher error. Even a current parent registration cannot supply that project's overlay.

Keep published asset paths separate from `<tools_dir>/pi`, the configured Pi executable and its resolved target, and the config directory's `assets/` and `playbooks/` source trees. Apply and preview reject overlapping destinations. A common tool and data directory is valid when its actual tool and asset destinations are separate. Fresh installs still follow the [protected-directory checks](#install-pi-with-pryce).

The Profile selection can contain up to 128 IDs across the four asset kinds. Each selected regular source file may contain up to 256 KiB (262,144 bytes), inclusive. The same inclusive limit applies to the combined text, including local Playbooks and any indexes appended to the Starter Skills. Reduce the size or number of selected assets if `show`, `apply --dry-run` or `apply` reports a text capacity error.

Publication separately checks that the serialized Profile ownership record fits within 256 KiB. That record includes asset generations, escaped text and publication metadata. A lone plain-text Prompt of exactly 256 KiB can pass source validation while the record for publishing it still exceeds its own limit. If the record is too large, select fewer or smaller assets and retry the preview. Capacity preflight preserves the current publication.

If publication inspection fails while ownership checks succeed, `show` keeps the publication error and still checks the sources. A known single-file or combined text limit violation yields `Config: invalid`. A source that cannot be read safely, such as a symlink, yields `Config: unknown`. A lone valid Prompt at the limit can yield `Config: valid` while publication remains `Applied: unknown` and `show` exits nonzero. See [recovery and reporting](#recover-and-republish).

Pryce retains the current and previous successful asset generations for Pi's reads after launch. Older copies become eligible for pruning. After clean or further asset publications, an already running Pi process may lose access to an older copy.

If pruning fails after publication, the new version stays active and the expired generation remains registered. For an asset conflict, JSON reports `publication: "updated"`, `cleanup: "pending"` and `cleanup_failed`. A same-input retry or preview reports `publication: "current"` while the conflict persists. Move the reported entries aside and retry the same command. `apply --dry-run` checks without writing. After pruning, later publication, restore and project unregistration use the retained generations, including for capacity checks and rollback.

Profile-wide `clean` removes only registered matching asset files, preserving native state, source assets and unrelated files. If a file was replaced, even with identical bytes, or cannot be inspected safely, clean preserves it and reports the path with a nonzero exit. It can still remove other matching outputs and keeps the record needed to retry. Move the reported file aside and rerun clean with the owning config and data paths. Preview with `clean --dry-run`. Project cleanup unregisters the exact overlay without removing shared assets.

### Use native MCP

Pi discovers MCP servers from its native user and trusted project `mcp.json` files. A trusted project can replace a user server with the same name. Manage these servers and trust decisions in Pi. Pryce never edits these files, grants project trust or isolates services a user has configured in Pi. Registering a Pryce project and selecting passive assets are independent of Pi's project trust.

## Assign roles in M2

OMP and DSH role assignments are planned for M2. Pi rejects `roles`. [Host capability matrix](DESIGN.md#host-capability-matrix).

# Configuring Pryce

Pryce manages named Pi Profiles on Linux and WSL2 with a usable `/proc`. Each Profile has its own native root. You can use Pi's native defaults, or configure named accounts, project-specific model choices and proxy selection. [Development status](ROADMAP.md#development-status).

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

3. Inspect the Profile, preview publication, then apply. `show` reports configuration, published state and Pi executable readiness separately. The preview writes nothing. The second apply with identical resolved inputs leaves the published files unchanged.

   ```sh
   demo_pryce show pi-work
   demo_pryce apply pi-work --dry-run
   demo_pryce apply pi-work
   demo_pryce apply pi-work
   demo_pryce show pi-work
   ```

4. Run Pi's version check through the absolute launcher path and then by name. Both commands start with an empty environment and supply only the temporary HOME and the runtime's `PATH`.

   ```sh
   launcher="$demo/home/bin/pi-work"
   env -i HOME="$demo/home" PATH="$PATH" "$launcher" --version
   env -i HOME="$demo/home" PATH="$demo/home/bin:$PATH" pi-work --version
   ```

   Pryce hands off to Pi via Unix `exec` with `PRYCE_PROFILE=pi-work` and `PI_CODING_AGENT_DIR` set to `"$demo/data/roots/pi-work"`. An unauthenticated `--list-models` check can complete with no models available. Use a persistent Profile launcher for sign-in and T3 Code. [T3 launcher instructions](T3_CODE.md#use-the-pi-launcher).

5. When finished with the launcher, preview and clean using the original configuration. Check that the publication is gone and any native state you created is still in the Pi root.

   ```sh
   demo_pryce clean pi-work --dry-run
   demo_pryce clean pi-work
   demo_pryce show pi-work
   ```

## M1.1 configuration and recovery

- All four management commands take an explicit Profile name and accept `--config-dir <path>` before or after the subcommand. Config lookup follows `--config-dir`, `PRYCE_CONFIG_DIR`, then `$XDG_CONFIG_HOME/pryce` or `~/.config/pryce`. Bare `pryce` displays help. `--help` and `--version` work without a Profile.
- For data, `PRYCE_DATA_DIR` takes precedence over top-level `data_dir` in L2 `config.local.toml`. The default is `$XDG_DATA_HOME/pryce` or `~/.local/share/pryce`. `tools_dir` and `bin_dir` in the same local file default to `<data_dir>/tools` and `~/.local/bin`. Keep local configuration out of Git.
- Relative `--config-dir`, `PRYCE_CONFIG_DIR` and `PRYCE_DATA_DIR` paths start from the management command's working directory. For example, `--config-dir ./cfg` and `PRYCE_DATA_DIR=./data` select sibling directories when used from the same working directory. Relative `data_dir`, `tools_dir`, `bin_dir` and `[hosts.pi] executable` paths in `config.local.toml` start from the configuration directory. `~` expands using `HOME` in either case.
- Use real directory components throughout the config path and paths to Pryce-managed directories, including data and launcher directories. Symlink components in those paths are rejected. The external Pi executable entry may be a symlink.
- To use Pi directly, add `[hosts.pi]` to `config.local.toml` and set `executable` to the path of the installed program. If that override is invalid, fix or remove it. With the override absent, Pryce checks only `<tools_dir>/pi/current/bin/pi`. Launcher lookup uses `PATH`, and `apply --install` uses it to find npm and Node. Host lookup never scans `PATH` or global installations for Pi.
- `apply` publishes `<bin_dir>/pi-work` as a symlink to Pryce. The adjacent `.pi-work.pryce.json` holds `version`, `profile` and `spec`. `spec` is the absolute path to `<data_dir>/compiled/profiles/pi-work/launch.json`. The persistent `<data_dir>/profiles/pi-work/owner.json` records the canonical config directory, Profile name and host.
- Preview with `apply --dry-run` or `clean --dry-run` before changing publication. Both previews and `show` are read-only. [Publication and recovery steps](#recover-and-republish).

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
- Explicit `env` and `secret` accounts require `openai-completions`, a distinct custom provider ID and an HTTP(S) base URL without credentials, query or fragment. Keep IDs distinct regardless of letter case. Once Pryce writes the provider's row to `models.json`, that ID stays bound to the account name, mode, protocol, endpoint and source reference across clean. Rotate usable values at the same reference. Choose a new ID when changing a previously published binding.
- The default explicit account needs a usable credential at apply and launch. At apply, a missing optional key omits that account and its routes from the plan. An omitted account acquires no new provider ownership and Pryce skips its native auth check. You can correct a never-published binding before supplying its key and applying with the same ID. Pryce clears inherited explicit key source variables even for omitted accounts. If a published optional route loses its key, restore the source or apply again to omit it before launching. A catalog alias outside the enabled list needs no key.
- `apply` updates Pryce's provider rows under `providers` in the Profile's native `models.json` and preserves other rows. A matching native `auth.json` entry conflicts with an explicit account when its routes are published or launched. Resolve the login conflict through Pi or select an unused custom provider ID. Pryce passes credentials through internal environment references and leaves native auth intact. It keeps credential values out of arguments, plans and diagnostics. [Managed file recovery](#recover-and-republish).
- With a configured model, Pryce sets Pi's initial `--provider` and `--model`. Before `--`, remove caller-supplied `--provider`, `--model`, `--models` and `--api-key` for that launcher. `--agent-dir` conflicts with the Profile root in both native and managed modes. Pi handles model switches and session resumes after startup.

```toml
[accounts.office]
provider = "openai"
mode = "native"
```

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
- **Unregister or move a project** — Run `pryce clean pi-work --project . --dry-run` and `pryce clean pi-work --project .` at the registered root. Unregistration affects that exact root for the named Profile. A parent registration can match again. After a move, pass the original absolute root to `clean --project` even if the directory no longer exists, then register from the new root. To retain an L6 override, use the new ID reported by `show` as its filename.

### Recover and republish

- If the publication cannot be inspected, `show` checks only the semantics of the Profile source and any requested project. It reports `Config: valid` for verified source, `Config: invalid` with the source error, or `Config: unknown` when evidence is insufficient. An ownership error takes priority and skips project and credential inspection. The command includes the project ID and selection sources when available and reports `Applied`, `Pi` and the original publication error on stderr. It exits nonzero with empty stdout and skips credential reads, native auth and model files, proxy helpers and TCP probes. When publication inspection succeeds, some semantic errors can still return before the summary. Unified reporting is planned for M1.5.
- Reapply an effective configuration change at the same fixed paths with `pryce apply pi-work`. Only the effective base plan changes its generation. Formatting edits, changes to source provenance and rotation of a usable credential at an unchanged reference leave the generation intact. Repeated identical apply leaves the publication untouched.
- Before moving published paths, or after an interrupted publication, run `pryce clean pi-work` with the original owning config and data paths, then `pryce apply pi-work` with the intended paths. Completed Profile-wide cleanup unregisters its projects. Reapply each wanted project at its root. Clean preserves the owner record, native roots including model files, logins, preferences and history, tools and source configuration.
- **Profile-wide cleanup blocked by an overlay** — If an overlay was replaced or cannot be verified, clean and its dry run report the absolute overlay path and exit nonzero. A real clean still removes other matching outputs and retains the project records needed to find that overlay again. Move the reported overlay aside safely and rerun the same `pryce clean pi-work` with the original config and data paths. Once cleanup succeeds, reapply the Profile and re-register projects as needed.
- **Missing managed provider row** — Model-row errors from management commands or the launcher identify the absolute `models.json` path, provider ID and remedy. For a missing managed row, follow the named `clean` and `apply` steps with the owning config and data paths. Clean leaves the native model file untouched.
- **Edited or unowned provider row** — Back up an edited managed row privately, then remove only the reported provider entry from `models.json`, preserving the rest of the file. Follow the missing-row recovery above and re-register any projects you need. To keep using the saved row in Pi, add it under a different unused provider ID. For an unowned row or a provider ID that conflicts by case, leave the existing row in place and use a new unused ID for the explicit account. Pryce refuses to adopt existing rows even when their contents match, including rows added after a binding was withdrawn. Repair malformed native JSON separately if reported.
- If a different config directory already owns that Profile name in the selected data directory, use the owning config, a separate Profile name or a separate data directory. Ownership survives clean.
- M1.4 is planned for native compatibility fields, assets and `--starter`. M1.5 is planned for snapshot `--restore`, bare Profile listing and JSON reports. [Roadmap](ROADMAP.md#v01--m1--daily-pi-use-on-linux-and-wsl2).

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

Preview and real apply share a preflight. An initial path conflict stops both before directory creation, npm, proxy probes or publication. Real apply reloads configuration and rechecks ownership, paths and state under the exclusive Profile lock. Under the tool lock it checks for a usable Pi again and verifies that `current` is free if installation is still needed.

- **Invalid override** — Correct `[hosts.pi] executable`, or remove it to use the default tool path.
- **Missing default tool** — With the override unset and `current` absent, preview with `pryce apply pi-work --install --dry-run` and then run `pryce apply pi-work --install`. This also repairs the tool for an already published Profile. `Profile is already current.` can follow a successful installation when the existing Profile outputs already match. Confirm `Pi: ready` with `pryce show pi-work` and run the reported launcher with `--version`.
- **Incomplete `current` or dangling symlink** — Repair the existing entry to restore a usable `bin/pi`, or move `<tools_dir>/pi/current` aside to let the missing-tool steps install a fresh copy. Pryce refuses to take over an occupied `current`. `clean` preserves tools and native roots.
- **Installation path conflict** — Adjust the reported `tools_dir` or `bin_dir`, then rerun the preview. When an existing publication must move to another path, follow the recovery steps above with the original owning configuration first.
- **Install failed** — Check Node, npm and the global proxy, then retry `apply --install`. A failed installation publishes neither a broken `current` nor a new launcher. Clearer install and repair feedback is planned for M1.5.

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

`show` can report static TCP reachability and probe time. It marks an untried helper as pending only when the total budget has time left. An exhausted total budget is an error. A reachable port alone cannot verify proxy forwarding, authentication or model traffic. `apply --dry-run` validates without writes, probes, helpers or npm. Plain `apply` publishes the plan without probing. For T3, the proxy and credential environment depends on the [provider process](T3_CODE.md#network-and-process-environment).

### Assign roles in M2

OMP and DSH role assignments are planned for M2. Pi rejects `roles`. [Host capability matrix](DESIGN.md#host-capability-matrix).

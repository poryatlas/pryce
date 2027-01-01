# Configuring Pryce

The M1.2 development build manages named Pi Profiles on Linux and WSL2 with a usable `/proc`. Each Profile has its own native root. You can leave initial model selection to Pi, or configure named accounts and project-specific model choices. [Development status](ROADMAP.md#development-status).

## Start with one native Profile

The temporary HOME and fresh configuration are for a smoke test without a login. Use your usual HOME and persistent config, data and launcher directories for daily use and sign-in.

1. Start at the repository root with Git, stable Rust and Cargo (edition 2024), and an independently installed, executable Pi on this Linux or WSL2 system. Keep Pi's runtime available on `PATH` if its installation requires one. Run these blocks in order in the same shell and stop at any error. Build Pryce before selecting a temporary HOME so Cargo can use your existing toolchain.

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

   Point the expected tool entry at the already installed Pi. Enter its absolute executable path at the prompt. `ln -sT` fails if the destination already exists.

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
- To use Pi directly, add `[hosts.pi]` to `config.local.toml` and set `executable` to the path of the installed program. If that override is invalid, fix or remove it. With the override absent, Pryce checks only `<tools_dir>/pi/current/bin/pi`. Pryce uses `PATH` for locating the named launcher and leaves installing Pi to you.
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

Only L2 and L4 accept `[accounts.<name>]`, `[env]` and top-level `unset_env`. L4 replaces a whole named account and can set or remove individual environment entries. L5 and L6 accept only `model` in the project selectors. Every selection that applies to this Profile must name an enabled model on the base default's account. The last selection wins after all applicable selections pass validation. If a selection fails, fix the layer and selector named in the error, even if another selector would override it.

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

Use ordinary non-secret values such as `EDITOR` and `PAGER`. Put `unset_env` before TOML tables so it stays top-level, and avoid setting and unsetting the same name in a layer. Reserved names include `PATH`, `HOME`, shell and loader controls, host identity, `PRYCE_*`, `T3_*`, proxy and terminal controls, and names with credential or endpoint markers such as `API_KEY`, `AUTH_TOKEN` or `BASE_URL`. An explicit `key_env` source cannot be set or unset in these tables. Inherited proxy settings, terminal settings and T3 transport variables pass through.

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

- Reapply an effective configuration change at the same fixed paths with `pryce apply pi-work`. Only the effective base plan changes its generation. Formatting edits, changes to source provenance and rotation of a usable credential at an unchanged reference leave the generation intact. Repeated identical apply leaves the publication untouched.
- Before moving published paths, or after an interrupted publication, run `pryce clean pi-work` with the original owning config and data paths, then `pryce apply pi-work` with the intended paths. Completed Profile-wide cleanup unregisters its projects. Reapply each wanted project at its root. Clean preserves the owner record, native roots including model files, logins, preferences and history, tools and source configuration.
- **Profile-wide cleanup blocked by an overlay** — If an overlay was replaced or cannot be verified, clean and its dry run report the absolute overlay path and exit nonzero. A real clean still removes other matching outputs and retains the project records needed to find that overlay again. Move the reported overlay aside safely and rerun the same `pryce clean pi-work` with the original config and data paths. Once cleanup succeeds, reapply the Profile and re-register projects as needed.
- **Missing managed provider row** — Model-row errors from management commands or the launcher identify the absolute `models.json` path, provider ID and remedy. For a missing managed row, follow the named `clean` and `apply` steps with the owning config and data paths. Clean leaves the native model file untouched.
- **Edited or unowned provider row** — Back up an edited managed row privately, then remove only the reported provider entry from `models.json`, preserving the rest of the file. Follow the missing-row recovery above and re-register any projects you need. To keep using the saved row in Pi, add it under a different unused provider ID. For an unowned row or a provider ID that conflicts by case, leave the existing row in place and use a new unused ID for the explicit account. Pryce refuses to adopt existing rows even when their contents match, including rows added after a binding was withdrawn. Repair malformed native JSON separately if reported.
- If a different config directory already owns that Profile name in the selected data directory, use the owning config, a separate Profile name or a separate data directory. Ownership survives clean.
- M1.3 is planned for proxy selection and `--install`. M1.4 is planned for native compatibility fields, assets and `--starter`. M1.5 is planned for snapshot `--restore`, bare Profile listing and JSON reports. [Roadmap](ROADMAP.md#v01--m1--daily-pi-use-on-linux-and-wsl2).

### Assign roles in M2

OMP and DSH role assignments are planned for M2. Pi rejects `roles`. [Host capability matrix](DESIGN.md#host-capability-matrix).

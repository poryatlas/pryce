# Configuring Pryce

M1.1 manages one native Pi Profile at a time on Linux and WSL2 with a usable `/proc`. Pi owns model selection, login, preferences and session history. [Verification record](ROADMAP.md#m11--launch-a-single-native-profile).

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
- Preview with `apply --dry-run` or `clean --dry-run` before changing publication. Both previews and `show` are read-only. For a changed publication or an interrupted apply, run `clean` with the original config and paths, then `apply`. Clean before moving config, data, tools or launcher directories. `clean` removes only matching registered artifacts and preserves the ownership record, native roots (including login, history and preferences), tools and configuration. If `clean` finds user replacements, it skips them, reports the conflicts and exits nonzero. [M1.1 launch and ownership rules](DESIGN.md#m11--one-native-pi-profile).
- Unsupported fields fail validation. Project overlays, accounts, environment overrides, proxy configuration, `--install`, `--starter`, `--json`, bare listing and `--restore` are planned work.

## Planned layered configuration

The remainder of this guide describes future milestones. Use the example above for M1.1.

### Configure two providers

The following files form one example. Use your own model IDs, endpoints and credential references. The example domains are reserved for illustration. Keep local files, `secrets.toml` and `projects/` out of Git.

**L1 · `config.toml`** defines portable aliases. Each alias points to a host model ID and a named account.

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

**L2 · `config.local.toml`** binds accounts and defines shared environment variables. Each account replaces its earlier definition as a unit, including provider, protocol, endpoint and authentication.

```toml
[accounts.office]
provider = "office-gateway"
protocol = "openai-completions"
base_url = "https://office.example.com/v1"
mode = "secret"
secret = "office-key"

[accounts.lab]
provider = "lab-gateway"
protocol = "openai-completions"
base_url = "https://lab.example.com/v1"
mode = "env"
key_env = "LAB_API_KEY"

[env]
EDITOR = "vim"
PAGER = "less"
```

Supply `office-key` in the private `secrets.toml` in the configuration directory (Unix mode `0600`). `secret` names an entry and `key_env` names an environment variable. The launcher resolves both at startup. Keep values out of examples, generated files, arguments and diagnostics. For native authentication, use `mode = "native"` and omit both references.

If you need a proxy, append these tables to the same local file. Pryce tries candidates in order and stops on the first reachable one. With the default `fail` policy it stops the launch if all fail.

```toml
[common]
proxy = "local"

[proxies.local]
candidates = ["http://127.0.0.1:7897", "http://127.0.0.1:7890"]
on_down = "fail"
```

**L3 · `profiles/pi-work.toml`** selects the default and the enabled aliases.

```toml
host = "pi"

[settings]
model = "work"
models = ["work", "fast", "review"]
```

The default and any assigned roles require usable accounts. Here, a missing `LAB_API_KEY` leaves the optional `review` route unavailable while `work` remains usable. Pryce reports unavailable routes and never substitutes another account. If a stored native credential would override an explicit binding, resolve the conflict through the host or use a separate Profile. Pryce leaves the native credentials intact. Two accounts for the same provider require distinct host provider IDs where supported, otherwise use separate Profiles.

**L4 · `profiles/pi-work.local.toml`** changes the editor and removes the shared pager for this Profile.

```toml
unset_env = ["PAGER"]

[env]
EDITOR = "nvim"
```

Use L2 and L4 for non-sensitive environment settings only. Proxy variables, credentials, `PATH`, `T3_MCP_*`, `PRYCE_*` and host identity variables are reserved. One shared value in L2 reaches all managed launchers unless overridden. Independent T3 providers can use the same values as an audit reference. See [T3 Code checks and setup guidance](T3_CODE.md).

**L5 · `.pryce.toml`** in a project can select a faster model for the same account.

```toml
[profiles.pi-work]
model = "fast"
```

**L6 · `projects/<project-id>.toml`** in the configuration directory can override that choice on this machine. Use the project ID reported by `show --project .`.

```toml
[profiles.pi-work]
model = "work"
```

Later layers win. Projects can only select enabled models bound to the account already assigned to each slot. Selecting `review` here would switch the default from `office` to `lab` and must fail. Projects cannot introduce new bindings.

### Check what will actually run

```sh
pryce apply pi-work
pryce show pi-work --project .
pryce apply pi-work --project . --dry-run
pryce apply pi-work --project .
```

Run the project commands at its root. From a subdirectory the launcher uses the closest registered ancestor for this Profile. Changing the applied base makes dependent overlays stale. Reapply the affected project before launching. `pryce clean pi-work --project .` unregisters only this root. A registered parent can match again. Projects share the Profile's native login and keep compiled overrides outside the repository.

Bare `pryce` summarizes Profiles. `show` explains which files supplied the effective values. Source validation and the applied state are separate. Fix invalid sources before recompiling.

| Applied state | Next step |
| --- | --- |
| `current` | The compiled configuration matches the inputs. Check host and credential readiness separately. |
| `outdated` | Preview the changes with `apply --dry-run`, then reapply the affected Profile or project. |
| `missing` | Run `apply` to generate the missing outputs. |
| `unknown` | Resolve the reported inspection problem before relying on the result. |

For a failed publication, preview recovery with `pryce apply pi-work --restore --dry-run`. Run `pryce apply pi-work --restore` to restore the previous managed settings for this Profile. Your source edits remain in place, so `show` may still report `outdated`. Correct the source before applying again. See [recovery and ownership](DESIGN.md#safe-publication-and-recovery).

### Assign roles in M2

**`profiles/omp-work.toml`** reuses the same aliases and accounts. Here `review` is required because it is assigned to a role. Pi does not accept role assignments.

```toml
host = "omp"

[settings]
model = "work"
models = ["work", "fast", "review"]

[settings.roles]
plan = "review"
task = "fast"
```

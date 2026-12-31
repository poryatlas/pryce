# Configuring Pryce

This guide describes the [planned M1 interface](ROADMAP.md). The [development build](../README.md#try-the-development-build) only shows help and version information. It cannot run the Profile commands below yet. The optional `omp` example targets M2.

## Start with one native Profile

```sh
pryce init pi-work --host pi
pryce show pi-work
pryce apply pi-work --dry-run
pryce apply pi-work --install
pi-work
```

On a fresh machine, `show` may report a missing host. Use `--install` to request installation or configure an existing binary and omit the flag. With no model selected, Pi manages its own model and login. Sign in through the generated Profile launcher to use its isolated state.

On Linux and WSL2 the configuration directory defaults to `$XDG_CONFIG_HOME/pryce` or `~/.config/pryce`. Pass `--config-dir <path>` to management commands to override `PRYCE_CONFIG_DIR`, which takes precedence over the platform default. Set `data_dir`, `tools_dir` and `bin_dir` at the top of `config.local.toml` to relocate generated files, external tools and launchers. `PRYCE_DATA_DIR` overrides `data_dir`.

`apply` writes a locator beside the launcher. Point T3 Code at the absolute launcher path. It can find the compiled configuration without a shell startup file or Pryce environment variables. Credentials in `env` mode still need a source variable in the launch environment.

## Configure two providers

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

## Check what will actually run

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

## Assign roles in M2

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

# Using Pryce with T3 Code

[Configuration](CONFIG.md) · [T3 Code Playbook](../library/playbooks/orchestrators/t3-code.md) · [Roadmap](ROADMAP.md)

## Use the Pi launcher

On the Linux or WSL2 system running Pi for T3, follow the publication steps for `pi-work` using your usual HOME and persistent directories. Run `pryce show pi-work` there to check readiness and get the absolute launcher path. Keep the `pi-work` filename on that path. The symlink name selects the Profile, and the adjacent locator points to the published spec. [Profile walkthrough](CONFIG.md#start-with-one-native-profile).

In **Settings → Providers**, set the managed Pi instance's **Command** to that absolute launcher path. For WSL2, use the path inside the selected distribution. Leave execution mode, session selection and transport arguments to T3. The launcher reads its published paths without shell initialization and uses Unix `exec` to preserve Pi's protocol streams. Pryce leaves T3 settings under your control. [T3 installation](https://github.com/pingdotgg/t3code/blob/main/docs/user/install.md) · [Pi provider setup](https://github.com/pingdotgg/t3code/blob/main/docs/user/providers-pi.md).

In the M1.1 check on WSL2 x86_64, an isolated T3 Code 0.1.18 instance used the absolute `pi-work` launcher path to start Pi 1.12.0 through Pryce. With synthetic configuration and a loopback-only endpoint serving a fixed reply, T3 reported the Pi provider as `ready` and `authenticated` and discovered one test model, excluding the `default` alias. A new T3 thread started a fresh native Pi RPC session and received the expected streaming reply on the first attempt.

`pryce clean` preserved the native Pi session history, and the temporary services were shut down. The run used no real credentials or cloud inference and left the user's provider settings untouched. The Markdown settings check is independent of this live run. [M1.1 verification record](ROADMAP.md#m11--launch-a-single-native-profile).

### Managed models and projects

With M1.2, a registered project's model follows the working directory of the launched Pi process. Apply the exact project root on the server. For a missing or stale closest overlay, run the launcher error's apply command on that server. It carries the exact project and published paths. For an overlay conflict, move the reported `overlay.json` aside before retrying. [Project setup and recovery](CONFIG.md#check-what-will-actually-run).

The same registration can narrow the Profile's published Skills, Prompts and Rules. Refresh each wanted project at its root after publishing a changed base selection or asset. Pi applies its own MCP discovery and project trust. [Asset selection](CONFIG.md#select-assets-for-a-profile-and-its-projects) · [Native MCP](CONFIG.md#use-native-mcp).

The launcher supplies the published initial model and provider when one is configured. For that mode, remove caller overrides of `--provider`, `--model`, `--models` and `--api-key` before the argument separator `--`. The launcher always reserves `--agent-dir` before that separator. Keep T3's mode, session and transport arguments. Pi handles subsequent model switching and session restores.

An explicit `key_env` reference must be available to both the management command and the T3-launched process. A private `secrets.toml` in the owning config directory is another supported source. For native login, use the verified login command from `pryce show pi-work` when available, then enter `/login` in Pi. Pi saves the login in the same Profile root used by T3. [Native sign-in](CONFIG.md#inspect-a-profile-and-sign-in).

In the M1.2 check on WSL2 x86_64, a fresh private T3 Code 0.1.18 instance launched Pi 1.12.0 through `pi-work`. Pryce generated `models.json` for a synthetic `mode = "secret"` account. T3 reported `ready` and `authenticated`, discovered one concrete model and received the expected fixed streaming reply on the first request in a fresh Pi RPC session. Clean preserved one session history file and the native model file. The test ports were closed. The run used an isolated loopback endpoint with synthetic credentials and left user provider settings untouched. The concurrent direct Pi RPC check was a separate M1.2 run. [M1.2 verification record](ROADMAP.md#m12--isolate-accounts-and-concurrent-projects).

In a separate M1.4 run on WSL2 x86_64, an isolated T3 Code 0.1.18 instance launched Pi 1.12.0 through Pryce. T3 reported `ready` and `authenticated`, discovered one synthetic model and received the fixed reply on the first request in a fresh native Pi RPC session. Clean preserved the native model file and session history, and test ports were closed. This run covered discovery, RPC and cleanup. The M1.4 asset checks used direct Pi RPC through Pryce. [M1.4 verification record](ROADMAP.md#m14--load-assets-and-check-t3-code-settings).

In the M1.5 check on WSL2 x86_64, isolated T3 Code 0.1.18 launched Pi 1.12.0 through the absolute Profile launcher. T3 reported `ready` and `authenticated` with a synthetic binding, discovered one model and received the expected loopback reply on the first request of a fresh Pi RPC session. Clean preserved native session history, and the test listeners were closed. [M1.5 verification record](ROADMAP.md#m15--diagnose-recover-and-release).

### Network and process environment

Prepare Pi and run any `apply --install` on the Linux or WSL2 system running the provider. npm and Node must be available to the installer. The Pi npm distribution needs Node on the T3-launched process's `PATH`. An interactive shell export reaches that process only if it inherits the export. Verify the provider's own environment when using `key_env` or inherited proxy variables. A private `secrets.toml` must be readable by the user running Pi and remain in the owning config directory. [Installation](CONFIG.md#install-pi-with-pryce) · [Account setup](CONFIG.md#choose-native-or-explicit-authentication).

For a Profile that should always use a named proxy, add `proxy = "worknet"` under `[settings]` in `profiles/pi-work.local.toml`, using a [defined proxy](CONFIG.md#choose-a-proxy), then run `pryce apply pi-work` and refresh any stale project overlays. A local registered project can select a different name or `off`. The launcher applies the policy inside Pi's process environment. `inherit` keeps the effective T3 provider variables, and `off` clears them for Pi. `PRYCE_PROXY` overrides a single launch when supplied to that process. A persistent provider setting for this variable would override every launch inheriting it.

Pryce's policy covers the launched Pi process and, under the global policy, its isolated npm installer. T3's service, other providers and their connections use their own settings. On the server running Pi, use `pryce show pi-work` to check the effective proxy's static TCP reachability. For a project, run `pryce show pi-work --project .` at its root. The diagnostic can report a proxy result alongside Pi or credential errors when the Profile and project checks pass. Verify forwarding and authentication with a fresh launch when you need to check actual model traffic. [Proxy selection and diagnostics](CONFIG.md#choose-a-proxy).

## Audit provider settings with Markdown

With [Starter](CONFIG.md#start-with-the-offline-starter), launch the published Pi Profile and ask for the `orchestrators/t3-code` Playbook by ID. The published Starter Skills refer to the Playbook and its optional local companion relative to their published location. For standalone use, give the agent the [T3 Code Playbook](../library/playbooks/orchestrators/t3-code.md) and the two Markdown Skills directly. Supply a read-only view or sanitized evidence in either workflow.

1. Ask [`env-audit`](../library/skills/env-audit/SKILL.md) to compare selected providers against the declared expectations. It reports differences and gaps in the available evidence.
2. Give the report to [`configure-env`](../library/skills/configure-env/SKILL.md). It groups common fixes, preserves deliberate exceptions and identifies the fields to change.
3. After making the changes yourself, ask `env-audit` to recheck the same fields using a fresh view.

Both Skills are read-only guidance. They leave files, provider settings, services and threads untouched. Client permissions govern what tools can do. [Configuration Skill standard](SKILLS.md).

### One check across multiple instances

Use these two synthetic views to reproduce the settings check. A T3 instance runs an agent and is distinct from a model account. Supply the expectations in the audit request or in `playbooks/orchestrators/t3-code.local.md`. If using Starter, apply after editing the local Playbook. For a real audit, select the server and provider instance IDs, then supply only the relevant non-sensitive fields from **Settings → Providers**. A provider catalog cannot establish environment values.

```markdown
## targets

- Check pi-team, dev-a and dev-b on the synthetic WSL2 development server.
- pi-team uses the expected absolute path to pi-work. Flag duplicate environment settings.
- dev-a and dev-b require explicit EDITOR=vim, PAGER=less and proxy A
  for HTTP_PROXY and HTTPS_PROXY. dev-b uses EDITOR=nvim by design.
- Lowercase proxy aliases, when present, must agree with their uppercase
  counterparts. Check NODE_USE_ENV_PROXY=1 only on dev-b.
- Exclude other.
```

Use proxy A and proxy B as aliases in the fixture. In round one, supply this view.

| Instance | Command | Visible environment |
| --- | --- | --- |
| `pi-team` | Expected absolute path to `pi-work` | Empty |
| `dev-a` | Outside the requested check | Complete list with `EDITOR=vim` and both uppercase proxies set to proxy A |
| `dev-b` | Outside the requested check | `EDITOR=nvim`, `PAGER=less`, both uppercase proxies set to proxy A and `https_proxy` set to proxy B. The view hides `NODE_USE_ENV_PROXY`. |
| `other` | Excluded | No evidence supplied |

The audit and recheck used these same inputs with the repository Skills and Playbook.

| Check | Round one | Round two |
| --- | --- | --- |
| `pi-team` command and environment | `PASS`. Command matched and no duplicate entries were needed. | `PASS` |
| `dev-a` editor and uppercase proxies | `PASS` | `PASS` |
| `dev-a` pager | `MISSING` from the complete list | Resolved |
| `dev-b` editor exception, pager and uppercase proxies | `PASS` | `PASS` |
| `dev-b` lowercase HTTPS proxy | `DIFF`. The uppercase and lowercase values differed. | Resolved |
| `dev-b` Node proxy flag | `UNKNOWN`. The view did not expose the field. | `UNKNOWN` |
| `other` | `SKIP` | `SKIP` |

The first checklist directed the person doing the audit to add `PAGER=less` on `dev-a`, align `https_proxy` with `HTTPS_PROXY` on `dev-b` and inspect the hidden Node flag before deciding whether to change it. To reproduce round two, supply a fresh view with just those two confirmed corrections. Keep the editor exception and leave the hidden flag unavailable. Ask `env-audit` to recheck.

The writable synthetic fixture had identical file and directory inventories, inode numbers, permissions, sizes, modification times and file hashes before and after both rounds. The exercise used no live T3 provider, settings, service or thread, and made no model requests. [Verification record](ROADMAP.md#m14--load-assets-and-check-t3-code-settings).

### Where to make a correction

- **Managed Pi** — Use the [absolute Profile launcher path](#use-the-pi-launcher) for **Command**.
- **Instance variables** — Edit only the indicated fields in that provider's settings. Verify network reachability and the effective process environment separately.
- **Whole background service** — If you intend a default for the entire service, see [T3's service environment guide](https://github.com/pingdotgg/t3code/blob/main/docs/user/background-service.md#configure-the-service-environment). Changes to `service.env` require a restart and may affect other providers. Check for instance overrides before choosing this wider scope.
- **Credentials** — Keep login and secret references private. Never supply raw settings, API keys, authenticated proxy URLs or MCP credentials for comparison. A masked value is unknown.

## Reference shared environment values

Use `[env]` in `config.local.toml` for non-sensitive values in Pryce-launched processes. These values can serve as expected settings for independent T3 providers. Check those providers' own settings for evidence. [Layered configuration](CONFIG.md#m12-layered-configuration).

```toml
[env]
EDITOR = "vim"
PAGER = "less"
```

# Using Pryce with T3 Code

[Configuration](CONFIG.md) · [T3 Code Playbook](../library/playbooks/orchestrators/t3-code.md) · [Roadmap](ROADMAP.md)

## Use the Pi launcher

On the Linux or WSL2 system running Pi for T3, follow the publication steps for `pi-work` using your usual HOME and persistent directories. Keep the `pi-work` filename on the launcher path. The symlink name selects the Profile, and the adjacent locator points to the published spec. [Profile walkthrough](CONFIG.md#start-with-one-native-profile).

In **Settings → Providers**, set the managed Pi instance's **Command** to that absolute launcher path. For WSL2, use the path inside the selected distribution. Leave execution mode, session selection and transport arguments to T3. The launcher reads its published paths without shell initialization and uses Unix `exec` to preserve Pi's protocol streams. Pryce leaves T3 settings under your control. [T3 installation](https://github.com/pingdotgg/t3code/blob/main/docs/user/install.md) · [Pi provider setup](https://github.com/pingdotgg/t3code/blob/main/docs/user/providers-pi.md).

In the M1.1 check on WSL2 x86_64, an isolated T3 Code 0.1.18 instance used the absolute `pi-work` launcher path to start Pi 1.12.0 through Pryce. With synthetic configuration and a loopback-only endpoint serving a fixed reply, T3 reported the Pi provider as `ready` and `authenticated` and discovered one test model, excluding the `default` alias. A new T3 thread started a fresh native Pi RPC session and received the expected streaming reply on the first attempt.

`pryce clean` preserved the native Pi session history, and the temporary services were shut down. The run used no real credentials or cloud inference and left the user's provider settings untouched. The Markdown settings check is independent of this live run. [M1.1 verification record](ROADMAP.md#m11--launch-a-single-native-profile).

### Managed models and projects

With M1.2, a registered project's model follows the working directory of the launched Pi process. Apply the exact project root on the server. For a missing or stale closest overlay, run the launcher error's apply command on that server. It carries the exact project and published paths. For an overlay conflict, move the reported `overlay.json` aside before retrying. [Project setup and recovery](CONFIG.md#check-what-will-actually-run).

The launcher supplies the published initial model and provider when one is configured. For that mode, remove caller overrides of `--provider`, `--model`, `--models` and `--api-key` before the argument separator `--`. The launcher always reserves `--agent-dir` before that separator. Keep T3's mode, session and transport arguments. Pi handles subsequent model switching and session restores.

An explicit `key_env` reference must be available to both the management command and the T3-launched process. A private `secrets.toml` in the owning config directory is another supported source. For routine native login, launch the Profile from your usual HOME so Pi saves the login in the same Profile root. [Account setup and recovery](CONFIG.md#choose-native-or-explicit-authentication).

In the M1.2 check on WSL2 x86_64, a fresh private T3 Code 0.1.18 instance launched Pi 1.12.0 through `pi-work`. Pryce generated `models.json` for a synthetic `mode = "secret"` account. T3 reported `ready` and `authenticated`, discovered one concrete model and received the expected fixed streaming reply on the first request in a fresh Pi RPC session. Clean preserved one session history file and the native model file. The test ports were closed. The run used an isolated loopback endpoint with synthetic credentials and left user provider settings untouched. The concurrent direct Pi RPC check was a separate M1.2 run. [M1.2 verification record](ROADMAP.md#m12--isolate-accounts-and-concurrent-projects).

### Network and process environment

Prepare Pi and run any `apply --install` on the Linux or WSL2 system running the provider. npm and Node must be available to the installer. The Pi npm distribution needs Node on the T3-launched process's `PATH`. An interactive shell export reaches that process only if it inherits the export. Verify the provider's own environment when using `key_env` or inherited proxy variables. A private `secrets.toml` must be readable by the user running Pi and remain in the owning config directory. [Installation](CONFIG.md#install-pi-with-pryce) · [Account setup](CONFIG.md#choose-native-or-explicit-authentication).

For a Profile that should always use a named proxy, add `proxy = "worknet"` under `[settings]` in `profiles/pi-work.local.toml`, using a [defined proxy](CONFIG.md#choose-a-proxy), then run `pryce apply pi-work` and refresh any stale project overlays. A local registered project can select a different name or `off`. The launcher applies the policy inside Pi's process environment. `inherit` keeps the effective T3 provider variables, and `off` clears them for Pi. `PRYCE_PROXY` overrides a single launch when supplied to that process. A persistent provider setting for this variable would override every launch inheriting it.

Pryce's policy covers the launched Pi process and, under the global policy, its isolated npm installer. T3's service, other providers and their connections use their own settings. Proxy endpoints in the plan must be reachable from the system running Pi. `show` can check static TCP reachability there. Verify forwarding and authentication with a fresh launch when you need to check actual model traffic. [Proxy selection and diagnostics](CONFIG.md#choose-a-proxy).

## Audit provider settings with Markdown

The [T3 Code Playbook](../library/playbooks/orchestrators/t3-code.md) is the reference example for the [configuration Skill standard](SKILLS.md). Give an agent the Playbook, the two Markdown Skills and the relevant sanitized settings. The Skills work independently of the Pryce binary and leave T3 settings, services and threads untouched.

1. Ask [`env-audit`](../library/skills/env-audit/SKILL.md) to compare selected providers against one set of expectations. It reports differences and gaps in the available evidence.
2. Ask [`configure-env`](../library/skills/configure-env/SKILL.md) for the shortest setup checklist. It groups common values, preserves deliberate exceptions and points to the exact fields to change.
3. After editing the settings yourself, ask for a recheck with fresh evidence. Verify a new provider process separately when needed.

### One check across multiple instances

For example, ask the agent to check the Pi launch command and compare the editor and proxy variables for two other instances. Include only the relevant, non-sensitive fields from **Settings → Providers** if a read-only view is unavailable. A provider catalog cannot establish environment values.

Supply expectations as a local Markdown override for the Playbook's `targets` section or as part of the audit request. Use actual instance IDs on the selected server. A T3 instance runs an agent and is distinct from a model account. The sample uses synthetic instance IDs and expected values.

```markdown
## targets

- Check the WSL2 development server.
- pi-team uses the pi-work launcher. Check Command and flag duplicate env settings.
- dev-a and dev-b should have explicit EDITOR=vim and PAGER=less entries.
- dev-b uses nvim for EDITOR by design.
- Both should use http://127.0.0.1:7897 for HTTP_PROXY and HTTPS_PROXY.
- Compare lowercase proxy aliases if present. Check NODE_USE_ENV_PROXY=1 on dev-b only.
```

A sample report using synthetic settings might read as follows.

```text
pi-team  PASS     Command points to pi-work. No duplicate variables required.
dev-a    MISSING  PAGER absent from the complete instance list. Expected less.
dev-b    PASS     EDITOR=nvim matches the exception.
dev-b    DIFF     HTTPS_PROXY and https_proxy disagree.
dev-b    UNKNOWN  NODE_USE_ENV_PROXY unavailable in the supplied view.
other    SKIP     Outside the selected set.
```

The checklist would suggest adding `PAGER=less` to `dev-a`, aligning the conflicting proxy spellings on `dev-b` and checking the hidden Node flag before deciding whether to change it. Leave the editor exception intact. A recheck should mark corrected rows as resolved and keep inaccessible fields unknown.

### Where to make a correction

- **Managed Pi** — Use the [absolute Profile launcher path](#use-the-pi-launcher) for **Command**.
- **Instance variables** — Edit only the indicated fields in that provider's settings. Verify network reachability and the effective process environment separately.
- **Whole background service** — If you intend a default for the entire service, see [T3's service environment guide](https://github.com/pingdotgg/t3code/blob/main/docs/user/background-service.md#configure-the-service-environment). Changes to `service.env` require a restart and may affect other providers. Check for instance overrides before choosing this wider scope.
- **Credentials** — Keep login and secret references private. Never supply raw settings, API keys, authenticated proxy URLs or MCP credentials for comparison. A masked value is unknown.

## Planned manifest and shared environment

The planned starter exposes the editable content selection in `config.toml`. Put reusable audit targets in `playbooks/orchestrators/t3-code.local.md` under that config directory. Keep other entries in the lists when adding the following selection.

```toml
[common]
playbooks = ["orchestrators/t3-code"]
skills = ["env-audit", "configure-env"]
```

The manifest is planned for M1.4. For an audit today, supply expectations in the request or Markdown override. M1.2 already supports `[env]` in `config.local.toml` for non-sensitive values in Pryce-launched processes. Those values can serve as an audit reference for independent T3 providers. [Layered configuration](CONFIG.md#m12-layered-configuration).

```toml
[env]
EDITOR = "vim"
PAGER = "less"
```

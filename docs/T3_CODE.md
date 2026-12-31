# Checking T3 Code provider settings

[Configuration](CONFIG.md) · [T3 Code Playbook](../library/playbooks/orchestrators/t3-code.md) · [Roadmap](ROADMAP.md)

The [T3 Code Playbook](../library/playbooks/orchestrators/t3-code.md) is the reference example for the [configuration Skill standard](SKILLS.md). It supplies the tool-specific checks for the same two Markdown Skills intended for Codex CLI, AGY and other tools. Neither Skill edits T3 settings, restarts services or changes threads.

1. Ask [`env-audit`](../library/skills/env-audit/SKILL.md) to compare selected providers against one set of expectations. It reports differences and gaps in the available evidence.
2. Ask [`configure-env`](../library/skills/configure-env/SKILL.md) for the shortest setup checklist. It groups common values, preserves deliberate exceptions and points to the exact fields to change.
3. After editing the settings yourself, ask for a recheck with fresh evidence. Verify a new provider process separately when needed.

**Available now** — Give an agent these Markdown files and a sanitized view of the selected fields. The Rust launcher, editable manifest and starter installation are planned for M1.

## One check across multiple instances

For example, ask the agent to check the Pi launch command and compare the editor and proxy variables for two other instances. Include only the relevant, non-sensitive fields from **Settings → Providers** if a read-only view is unavailable. A provider catalog cannot establish environment values.

In M1, select the content in `config.toml`. Keep any other entries in the lists.

```toml
[common]
playbooks = ["orchestrators/t3-code"]
skills = ["env-audit", "configure-env"]
```

Define shared non-sensitive values in `config.local.toml`. These apply to Pryce launchers. For an independent T3 provider they serve as a comparison reference only.

```toml
[env]
EDITOR = "vim"
PAGER = "less"
```

For repeated checks, put your expectations in `playbooks/orchestrators/t3-code.local.md` in the active config directory. This replaces the Playbook's `targets` section. Use actual instance IDs on the selected server. A T3 instance runs an agent and is distinct from a model account.

```markdown
## targets

- Check the WSL2 development server.
- pi-team uses the pi-work launcher. Check Command and flag duplicate env settings.
- dev-a and dev-b should have explicit EDITOR and PAGER entries matching [env].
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

## Where to make a correction

- **Managed Pi** — Set **Settings → Providers → Command** to the absolute launcher path on the machine running Pi. Keep the final name, such as `pi-work`. In WSL2 use the selected distribution's path. Leave execution mode and session selection to T3. Check discovery and a fresh RPC thread separately. See [T3 installation](https://github.com/pingdotgg/t3code/blob/main/docs/user/install.md) and [Pi provider setup](https://github.com/pingdotgg/t3code/blob/main/docs/user/providers-pi.md).
- **Instance variables** — Edit only the indicated fields in that provider's settings. Keep dynamic proxy fallback in the [Profile](CONFIG.md). A saved setting cannot establish network reachability or what an existing process inherited.
- **Whole background service** — If you intend a default for the entire service, see [T3's service environment guide](https://github.com/pingdotgg/t3code/blob/main/docs/user/background-service.md#configure-the-service-environment). Changes to `service.env` require a restart and may affect other providers. Check for instance overrides before choosing this wider scope.
- **Credentials** — Keep login and secret references private. Never supply raw settings, API keys, authenticated proxy URLs or MCP credentials for comparison. A masked value is unknown.

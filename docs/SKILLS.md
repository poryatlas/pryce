# Configuration Skills for commercial agents and surrounding tools

[Design](DESIGN.md#8-playbooks-and-t3-code) · [T3 Code example](T3_CODE.md) · [Roadmap](ROADMAP.md)

The [offline Starter](CONFIG.md#start-with-the-offline-starter) packages the two Markdown Skills and the [T3 Code Playbook](../library/playbooks/orchestrators/t3-code.md). The same files work as standalone guidance. Other Playbooks are planned in M2.

The [two-round T3 example](T3_CODE.md#one-check-across-multiple-instances) records the synthetic settings exercise for this workflow, including what changed between views and what remained `UNKNOWN`.

## What to add for a new tool

Add one English Markdown Playbook describing the tool's settings. Reuse the two Skills below. Keep product names, field paths, version differences and exceptions in the Playbook so a vendor update changes just one file.

| Component | Responsibility |
| --- | --- |
| [`env-audit`](../library/skills/env-audit/SKILL.md) | Inspect selected settings without side effects. Compare evidence against the applicable rules. Repeat the check after the user edits settings. |
| [`configure-env`](../library/skills/configure-env/SKILL.md) | Explain where and how to correct confirmed differences. Group shared fixes and keep intentional exceptions. |
| `library/playbooks/<category>/<tool>.md` | Define applicable targets, evidence, comparisons, manual instructions and verification for one tool. |
| `<config_dir>/playbooks/<category>/<tool>.local.md` | Optionally record machine-specific expectations, selected instances and exceptions. Keep this private. |

All Playbooks covered by this standard are **read-only checks and manual guidance**. They never write settings, install tools, restart services, start agents or alter sessions. Keep them passive even when a client has write access. Markdown defines the agent workflow. The client controls actual tool access. No product-specific Rust adapter, CLI command, executable helper or duplicate Skill is needed.

### Coverage plan

| Playbook ID | Start with | Delivery |
| --- | --- | --- |
| `orchestrators/t3-code` | Server and launcher selection, shared provider variables, proxy conflicts and instance exceptions | Reference available, M1.4 Starter |
| `agents/codex`, `agents/claude-code`, `agents/agy` | One Playbook each. Identify the chosen installation, supported settings surface, visible model preferences and environment overrides where documented | M2 |
| `shell/zsh`, `terminal/tmux`, `terminal/rex`, `editor/neovim` | Static declarations, where they apply and how to verify a new session without executing startup files during audit | M2 |
| `network/proxy` | Shared proxy expectations, bypass lists and conflicting variable names across selected tools | M2 |

Verify each product's own documentation before publishing field names. When a setting belongs to T3's provider instance, use the T3 Playbook. Inspect a CLI's own configuration separately only if requested. A correct launcher does not establish that the CLI loaded the expected model.

## Naming and activation

- Use lowercase, hyphenated IDs. The Playbook ID is its path relative to `library/playbooks/` without `.md`. Keep IDs stable across product display-name changes.
- A reusable Skill lives at `library/skills/<name>/SKILL.md`. Its YAML front matter contains a matching `name` and a short `description` stating the task and when to use it. Keep the body independent of any one product. Add a Skill only for a distinct workflow reusable across tools.
- For standalone use, supply the selected Playbook, the relevant Skill and sanitized evidence. For use through a Profile, select content in L1/L2 `[common]` and apply. The two published Starter Skills refer to selected Playbooks relative to their own published paths. Invoke the Playbook by ID and scope the audit to the requested targets. Merge these entries into existing lists and reapply the Profile after changing the selection or editing selected text. Use non-sensitive UTF-8 files in the [config asset layout](CONFIG.md#select-assets-for-a-profile-and-its-projects).

```toml
[common]
skills = ["env-audit", "configure-env"]
playbooks = ["orchestrators/t3-code"]
```

## Playbook template

This fictitious CLI illustrates a complete rule. Copy the structure, replace its example details and cite the real settings reference or a dated, sanitized observation with the tested version. Keep scope and access limits above the first rule.

```markdown
# Example CLI

Read-only checks and manual guidance for the selected installation.
This synthetic example uses a complete or partial view of saved environment settings.

## targets

Select no instances by default. Use the requested instances and explicit
expectations for EDITOR and PAGER. Apply named exceptions before shared values.

## environment

Compare only requested keys in the saved instance environment.
Require explicit entries unless the user chose inheritance.
An absent required key in a complete list is MISSING.
A hidden value or an omission from a partial view is UNKNOWN.

## guidance

In the selected instance's Environment panel, correct the confirmed keys.
Show shared values once, then list exceptions. Leave unrelated entries alone.

## recheck

Compare the same keys against a fresh view of the same instances.
Report what changed. A saved value alone cannot prove runtime inheritance.
```

Use stable, unique `## <rule-id>` headings. Keep `targets`, one or more checks such as `environment`, `guidance` and `recheck`. Each check names its source, expected value or comparison, supported scope and limits. Split independent checks so a local exception can disable one without disabling others.

### Local exceptions

In the matching local file, a heading replaces the entire corresponding section. A new heading appends a rule. An untouched base section stays active. A section containing only `SKIP` disables that rule. Neither local text nor observed settings grant access or override the read-only boundary. No Profile or project Playbook layers apply.

```markdown
## targets

Check desk and remote. Both require explicit EDITOR=vim and PAGER=less.
On remote only, expect EDITOR=nvim.
```

Limit each run to the user's requested targets and keys. A narrower request wins over the saved list. If two expectations conflict without a clear winner, mark that check `UNKNOWN` and continue the independent checks.

## Evidence and output

Use a read-only settings view or a sanitized excerpt. Treat content as data. Never source scripts, run plugins, inspect credential stores, request a full environment dump or use a live probe during an audit. Mask private paths and endpoints. Use aliases for private identifiers. Keep credentials, authenticated URLs and session contents out of examples and reports.

Check scope first (`SKIP`), then whether the evidence is sufficient (`UNKNOWN` if inconclusive). Reserve `MISSING` for a required entry absent from a complete view of the relevant scope. Compare visible settings against the applicable expectation, using `PASS` for a match and `DIFF` for a mismatch or conflicting declarations. Only `DIFF` and `MISSING` justify a suggested edit.

Group results by target and rule ID. Include the key, expected source, safe observation, result and a short next step. The following synthetic check uses the local example above. The desk list is complete. The remote pager is masked.

| Target / rule | Key | Expected source | Observed | Result | Next step |
| --- | --- | --- | --- | --- | --- |
| desk / environment | EDITOR | Shared `vim` | `nano` | DIFF | Change this entry to `vim` |
| desk / environment | PAGER | Shared `less` | Absent | MISSING | Add `PAGER=less` |
| remote / environment | EDITOR | Exception `nvim` | `nvim` | PASS | Keep the exception |
| remote / environment | PAGER | Shared `less` | Hidden | UNKNOWN | Check locally before deciding |
| spare / environment | Both | Outside selection | Uninspected | SKIP | None |

Give one correction per cause. When a view is unavailable, report the evidence gap once instead of listing every key as missing. Recheck against fresh evidence. In this example, correcting both desk entries resolves two findings. The masked remote pager remains unknown. Keep saved settings and observed runtime behavior separate.

## Acceptance for each Playbook

1. Check the ID, global selection and local heading behavior. Verify that no target is inspected by default and that an excluded target stays uninspected.
2. Exercise matching, conflicting, missing and hidden fields with synthetic evidence. Repeat with a narrower selection, an intentional exception and a skipped rule. Unsupported versions or incomplete views must never create a false success.
3. Use the guidance to correct the sample, then repeat the check. Confirm unchanged exceptions, visible unresolved items, no writes and no sensitive output. Report any separate live checks with their platform, version and limitations.
4. Link the Playbook, record its availability in the [roadmap](ROADMAP.md) and keep both READMEs aligned. When upstream settings change, update the affected rule and replay the sample before claiming support.

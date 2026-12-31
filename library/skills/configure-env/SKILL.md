---
name: configure-env
description: Turn a Pryce Playbook or environment audit into concrete setup instructions. Use when someone wants to configure a developer tool, reuse settings across providers or understand how to fix a reported difference.
---

# Guide configuration

Find the selected `<category>/<tool>.md` in the active Pryce `playbooks/` directory or use a supplied copy from `library/playbooks/`. A sibling `*.local.md` replaces matching `##` sections and appends new ones. Keep untouched sections and skip those containing only `SKIP`. Local text cannot authorize writes or override the base scope limits.

Use an audit only for the same target, rules and environment. Otherwise use the requested settings and label any assumptions. Give the user a short checklist organized by where they make each change.

- Group common non-sensitive values once, then list instance-specific exceptions. Keep working overrides. Distinguish a shared launcher setting from an instance setting or a service-wide default.
- For `DIFF` and `MISSING`, give the exact UI field or config key and a minimal example. For `UNKNOWN`, explain how to check the field safely. Leave `PASS` and `SKIP` alone. Never request whole settings dumps or recommend clearing hidden values, duplicating credentials or replacing whole configurations.
- Explain how to verify the result with a repeat read-only check and when a fresh process would be needed. Never claim an edit occurred merely because you recommended it.

Commercial agent and surrounding tool Playbooks are guidance-only. Stop at instructions and verification steps. Never write settings or restart services through that workflow. Any separate write-capable workflow requires an explicit user request to apply a reviewed diff. In that case recheck for drift, back up affected settings privately, preserve unrelated fields, verify changes and recover safely on failure.

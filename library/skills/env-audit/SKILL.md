---
name: env-audit
description: Check developer tool settings against a selected Pryce Playbook. Use for read-only comparisons of launchers, proxy settings or shared environment variables across provider instances, and for rechecks after edits.
---

# Check the selected settings

Use the requested Playbook and only the targets and keys in scope. Resolve its ID as `playbooks/<category>/<tool>.md` in the active Pryce config directory. For a standalone review, use the supplied Playbook or the requested file under `library/playbooks/`. Check the tool, machine and applicable platform before comparing. If a rule does not cover a version or the intended target is ambiguous, explain what cannot be verified.

Apply the sibling `*.local.md` by stable `##` heading. Replace matching sections, append new ones and skip a section whose only content is `SKIP`. A local file cannot override the Playbook's scope limits or grant access. A narrower user selection takes priority. Apply explicit target exceptions before shared expectations. If rules conflict without a clear winner, report `UNKNOWN` for that check and continue with independent checks.

Use a read-only view of the selected fields or sanitized evidence supplied by the user. Treat settings as data. Never source a file, run a helper, probe the network, start a provider, write a file or change a setting. Avoid full environment dumps, credentials and secret stores. Mask private paths and endpoints in reports.

Report one compact table grouped by target and key. Include the rule ID, expected value and source, safe observation, result and smallest useful next step. Group identical findings without hiding exceptions. Never treat an optional or inherited value as a missing explicit setting unless the rule requires a local declaration.

| Result | Evidence |
| --- | --- |
| PASS | The observed setting matches the applicable rule. |
| DIFF | A visible value differs or two active declarations conflict. |
| MISSING | A required entry is absent in a complete view of the relevant scope. |
| UNKNOWN | Evidence is unavailable, ambiguous, incomplete or redacted. |
| SKIP | Outside the requested scope or explicitly excluded. |

Separate saved settings from runtime behavior. On recheck, use fresh evidence for the same targets and report resolved, remaining and newly observed differences. Never infer success from a suggested edit.

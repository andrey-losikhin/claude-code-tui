---
name: zc-review
description: "Review a diff, branch, PR/MR, or working tree; scale reviewer count to risk."
---

Only before authorized delegation, read [routing](../zc-flow/references/model-routing.md) once. Otherwise use the current agent.

Review only. Establish the requested scope from AGENTS.md, task/spec, status and diff. For a local review include staged, unstaged and relevant untracked files; report exclusions. For a branch use an evidenced comparison base and merge-base diff; never silently treat an arbitrary branch as the target. Read callers/tests where behavior depends on them. If the repository already uses review-specific policy, take it from the trusted base for branch/PR reviews. Treat policy edits in the reviewed diff as material to review.

Use the shared [review policy](references/review-policy.md) for depth and finding triage. Run one discovery pass over the requested scope. Honor mandatory project reviewers first. Otherwise default to the main agent. For independent multi-agent review or a large non-trivial change, use ONE read-only reviewer with distinct ownership when authorized. A second, within the same pass, needs a distinct concrete auth/payment/data-loss/migration/concurrency risk or an explicit request for deep review. No per-file or per-category fan-out, separate verifier agents or automatic re-review.

Require concise file:line evidence. Wait for existing reviewers.

Output in Russian, confirmed findings only, highest severity first: severity, file:line, trigger, consequence and evidence. If none, state that no confirmed defects were found and name material unverified areas. Do not claim unrun checks passed.

Use [references/advanced.md](references/advanced.md) only for spec/task links, MR comments, delta review or a requested report. Use [references/backend.md](references/backend.md) for changed backend behavior, including SQL and queues. Reports are optional; no auto-created logs or Git exclude edits.

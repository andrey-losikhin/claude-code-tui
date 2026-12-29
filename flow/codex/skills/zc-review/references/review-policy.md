# Review policy

Use one discovery pass for the requested scope. Reuse the same evidence for triage and verification. Compare each material requirement with actual behavior and test evidence. Check affected callers for regressions against the base. Missing evidence alone is not a defect.

- Quick for mechanical, local changes. Inspect the full scoped diff and direct assumptions.
- Standard for behavior changes. Trace changed contracts through relevant callers, failure paths and test assertions.
- Deep for a named high-impact risk or an explicit request. Trace that risk across affected boundaries, including older data, rollback or concurrent execution where relevant. Reviewer count follows the invoking skill.

## Triage

Try to disprove every candidate before reporting or fixing it. Require a reachable scenario, a concrete consequence, a link to the reviewed change and evidence from code or a focused check. Group symptoms of the same root cause under one finding. Drop polish, unsupported hypotheticals and unrelated pre-existing defects. A test gap is actionable only when tied to an explicit requirement or a concrete regression scenario and a material consequence.

Rank confirmed findings by impact and reachability. Fix within scope when authorized and the expected behavior is established. Record decisions needed and evidence gaps separately from confirmed findings. A material unresolved defect or relevant failing check prevents reporting the affected acceptance criterion as verified.

## Stop after verifying the fixes

1. Freeze the list of confirmed findings after triage. If there are no authorized actionable fixes, finish with the disposition and any remaining risks. Otherwise batch the actionable fixes, then verify their original scenarios, inspect the fix delta and directly affected contracts, and run the affected checks. Include relevant failures exposed by those checks or regressions introduced by the fixes. Leave wider discovery for a separately requested review.
2. Allow one additional targeted fix batch only for a confirmed finding that survived the first batch, a concrete regression introduced by the fixes or an actionable failure in an affected check. Verify only those changes and checks. If a material issue still remains, report it with evidence and the next decision or check. Finish the current review without another automatic cycle. A clearly transient check may be retried once within the same verification step.
3. Ask an existing reviewer at most once about a specific unresolved question when that answer can change the disposition. During verification, run no fresh reviewer team. No full re-review solely because fixes landed, a check was retried or the task resumed. A new full pass requires an explicit request or a materially changed scope with a stated reason and a new baseline.

In persisted flows, retain the reviewed baseline and phase, dispositions and whether the extra batch was spent. Record it as started before editing so a resumed batch continues within the same limit. Identify a dirty-tree baseline with scoped content identity including relevant untracked files, not HEAD or a timestamp alone. When the baseline cannot be reconstructed on resume, state the gap and use the recorded findings and known changed areas for focused verification. Do not claim prior coverage for unknown changes.

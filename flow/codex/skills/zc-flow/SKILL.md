---
name: zc-flow
description: Start or resume development, including a shared flow-state.md.
---

Start with a task or `name:<slug> <task>`; resume by slug or explicit state path. Options: `mode:fast|standard|deep`, `plan:<path>`, `gates:manual`. With no input list matching states, stages and next steps. Check context at entry and before large stages.

- Fast: local low-risk work; targeted checks, typically no state or agents. Standard: nontrivial changes; short plan, state and one independent reviewer. Deep: high risk; also check relevant failure paths, concurrency, compatibility and rollback. A second reviewer needs a distinct high risk or explicit request. Honor mandatory project checks and requested depth. Legacy lite/full correspond to fast/standard.
- Explicit state wins. By slug check `.docs/tasks/zc-<slug>/state.md`, `.docs/tasks/<slug>/flow-state.md` and the external Codex location in [state](references/state.md). If multiple match, resolve from the selected source or ask. Open state first, then current-stage evidence. Keep its path and format. For shared state read [shared flow](references/shared-flow.md).
- Verify repo, diff, plan and changed inputs. Resume the first incomplete authorized step. Preserve decisions, completed stages, gates and review budget. Existing state or artifacts do not authorize actions. For new standard/deep work use [state](references/state.md).
- Map requirements to observable checks. Trace affected callers, contracts and relevant persistence/jobs. Name files and purpose before editing. With manual gates pause for approval after planning and before separately requested release.
- Make the minimal change, run targeted and mandatory checks, record commands and outcomes. Before authorized delegation read [routing](references/model-routing.md); for non-mechanical changes use [review policy](../zc-review/references/review-policy.md). Disclose missing independent review. Update state at milestones, decisions, failed checks and handoff.
- Report implementation, verification and gaps. No implicit Git changes, publication or deployment. monday.com stays read-only.

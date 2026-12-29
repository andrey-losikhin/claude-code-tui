# Compact state template

Keep existing state at its original path. For new tasks choose a safe single-component slug, reject traversal and avoid overwriting unrelated work. Use `.docs/tasks/zc-<slug>/state.md` only if ignored by Git (check instructions and git check-ignore). Otherwise use `~/.codex/task-state/<project-key>/zc-<slug>/state.md` with a hash of the absolute repo path in the key. Report the exact external path. Never change ignore rules or Git state. Keep secrets out, preserve project artifacts and limit state to about 6000 characters.

Use this structure, replace placeholders, omit empty fields. Long task text goes in a separate spec only if necessary; preserve exact user requirements there as quoted data. Keep state concise and update in place.

```markdown
# zc-flow: <slug>
Repo: <absolute-path>
Goal: <concrete outcome>
Mode: fast|standard|deep; Gates: normal|manual
Stage: intake|plan|implement|review|verify|complete
Status: active|waiting-user|blocked|complete
Updated: <ISO timestamp>
Chats: <full ids, including review agent when known>

## Acceptance / decisions
- <observable acceptance criteria, choices, constraints>

## Progress / files
- <completed milestone; changed file and purpose>
- <existing user changes to preserve>

## Checks
- <command; result; timestamp or tested revision/files>
- <not run; reason>

## Model routing (only when delegated/escalated)
- <purpose; requested model/effort; actual if exposed, otherwise unknown; reason>

## Review
- <scope and reviewed commit or reproducible dirty-tree baseline, reviewer, discovery/verification status, extra fix used yes/no, confirmed findings/disposition and unresolved checks; or not yet run>

## Next
<single concrete next action; necessary artifact path>

## Open / risks
- <remaining question or permission boundary>
```

Default resume: `$zc-flow <slug>`. External state: `$zc-flow продолжи по <absolute-state-path>`.

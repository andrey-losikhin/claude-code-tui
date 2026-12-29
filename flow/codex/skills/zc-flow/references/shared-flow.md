# Shared flow-state.md

The app can send «Продолжи задачу … по .docs/tasks/<slug>/flow-state.md». Use that file directly. Preserve the existing stage table, artifact paths, gates, headings and filename so the next agent can resume the same task.

- Read the state and «Следующее действие» first. At an agent switch start with this file, the selected repo and the next step. Search tz.md, plan.md, testplan.md, decisions.md and evidence by heading or acceptance criterion; read only matching sections for the current stage. Search history by topic. Resolve paths in the selected repo/task and verify the current diff before edits.
- Follow the recorded stage order and pending gates. Verify that approvals and results still apply to current artifacts. Preserve completed stages; reopen only with evidence or by request. A pending manual gate requires a current decision before any gated action.
- After each milestone update the existing row, gate, evidence and «Следующее действие» in place. Keep entries short; link to logs and reports. At handoff use the same file with `$zc-flow продолжи по <absolute path>`. Do not create a second state or copy the shared file into the Codex format.

- Keep handoff to the stage, pending gate, current decisions, evidence paths and one concrete next action. For large logs and diffs, filter by failing test, ID, time range or changed file before bringing output into the session. Open a fresh session at an actual agent or context boundary when needed.

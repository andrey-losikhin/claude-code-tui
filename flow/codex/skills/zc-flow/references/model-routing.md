# Delegation only

Keep the current main model and effort. Never spawn to simulate switching, rerun a stage, or change config. Workflow limits and explicit user/project choices apply.

Use correctness_reviewer for the default independent review, fork_turns="none", no children. Use skeptic_reviewer only for a distinct unresolved risk and test_reviewer for a specifically requested test review. These three agent names are optional user configuration; when one is missing, use a default read-only subagent with the same role. Give absolute repo path, goal, acceptance criteria, scope/base, focused file or hunk pointers and check results. No history or whole diffs. Request confirmed file:line evidence and unknowns. Wait and reuse.

Check live model/effort options once if selection is allowed. Set both explicitly when permitted. Suggested choices:
- Independent semantic review: gpt-6.2-sol medium, high for concrete auth, payment, migration, concurrency or data-loss risks.
- Unusually hard or unresolved reasoning: gpt-6.3-astra medium within the existing budget. Narrow the question first. No automatic retries or extra reviewers. Advisors cannot independently review their own design.
- Simple mapping only: gpt-6-luna if available, otherwise Sol low.

Fallback to available equivalent Sol or Astra. Never use Luna alone for semantic review. If no suitable authorized reviewer is available, review locally and disclose the limitation. In flow state record purpose, reason, requested settings and actual if exposed (else unknown). Reuse on resume unless scope, risk or availability changes.

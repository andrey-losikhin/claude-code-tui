# Task flow for Claude Code and Codex

[Русская версия](README.ru.md) · [VertuhAI](../README.md)

Commands, agents and scripts that lead a task from requirements to release readiness.
VertuhAI reads the task state they keep and uses it to group chats, show the stage and
continue the task in a fresh chat.

> The prompts are written in Russian and the agents answer in Russian.

## Install

Needs Claude Code, Python 3.10+, Git and Bash. Codex is optional.

```sh
./flow/install.sh --dry-run   # only show what would change
./flow/install.sh             # copy to ~/.claude, and to ~/.codex if it exists
```

- `--no-codex` or `--codex` skips or forces the Codex part.
- Your settings are not touched. If a file with the same name already exists and differs,
  nothing is installed and the files are listed. `--force` first copies them to
  `~/.claude/backups/`.
- To update, pull the repository and run the installer again. Files you did not edit are
  updated without `--force`.
- To remove the flow, delete the files listed in `~/.claude/.vertuhai-flow.sha256`.

Restart Claude Code after the installation.

## Start a task

```text
/z-flow name:t1042-fix-login <what has to be done>
/z-flow t1042-fix-login                      continue the task
```

A task name is `t<number>-<short-name>`; use the number from your tracker or any other.
In VertuhAI press `Alt+Space`, then `D` to continue in Claude, `X` in Codex or `R` for a
review by Codex. The Codex command is `$zc-flow`.

| Stage | What happens | Command on its own |
| --- | --- | --- |
| 0 | Requirements, answers found in the code | |
| 1 | Plan with risks, waits for your approval | `/z-plan` |
| 2 | Test plan, approved together with the plan | `/z-testplan` |
| 3 | Development | `/z-dev` |
| 4 | Review by several agents, each finding is checked | `/z-multireview` |
| 5 | Tests on a local stand | `/z-testrun` |
| 6 | Release readiness and summary | `/z-ship` |
| 7 | External review, on request | `review:<file>` |
| 8 | Security check, on request | `/z-security` |

Also included: `/z-bughunter` finds the cause of a bug, `/z-researcher` studies a project,
`/z-ask` answers a question about the code, `/z-resume` continues an old chat from a digest.

The flow does not commit, push or deploy on its own. It writes its files to `.docs/` of the
project and keeps that directory out of Git. A full run starts many agents and uses a lot
of tokens; `mode:lite` is for small tasks.

## Optional parts

Without any of them the step is skipped and the report says so.

- [Context7](https://context7.com) for library documentation.
- monday.com connector for requirements, read only.
- `GITLAB_TOKEN` with the `read_api` scope for merge request comments and CI, read only.
- Graphify for a code graph, Playwright MCP for UI tests, Strix for a dynamic security scan.

Three hooks help but are not enabled by the installer. Add them to `hooks.UserPromptSubmit`
in `~/.claude/settings.json` if you want them:

| Command | Effect |
| --- | --- |
| `python3 ~/.claude/scripts/ctx_check.py hook` | warns when the chat context gets large |
| `python3 ~/.claude/scripts/flow_title.py` | names the chat after its task |
| `python3 ~/.claude/scripts/lessons.py hook-prompt` | suggests recording a lesson after a correction |

Project settings such as the base branch are stored in `.docs/flow-config.md`; the flow asks
for missing ones once.

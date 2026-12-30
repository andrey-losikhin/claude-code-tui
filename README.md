<p align="center">
  <img src="assets/vertuhai.svg" width="480" alt="VertuhAI">
</p>

<p align="center"><b>A watchtower for your coding agents.</b><br>
Many Claude Code and Codex chats in one terminal window, and you always see which one needs you.</p>

<p align="center">
  <a href="README.ru.md">Русский</a> · <a href="#install">Install</a> · <a href="#how-to-use">How to use</a> · <a href="docs/guide.md">Guide</a> · <a href="flow/README.md">Task flow</a> ·
  <a href="CHANGELOG.md">Changelog</a> · <a href="CONTRIBUTING.md">Contributing</a>
</p>

[![CI](https://github.com/andrey-losikhin/vertuhai/actions/workflows/ci.yml/badge.svg)](https://github.com/andrey-losikhin/vertuhai/actions/workflows/ci.yml)
[![CodeQL](https://github.com/andrey-losikhin/vertuhai/actions/workflows/codeql.yml/badge.svg)](https://github.com/andrey-losikhin/vertuhai/actions/workflows/codeql.yml)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)

![VertuhAI with several open chats, usage limits, running agents and a Markdown note](docs/images/workspace.en.png)

<sub>Screenshots show synthetic data.</sub>

## What it is

VertuhAI is a terminal workspace on top of the official `claude` and `codex` command-line
tools. It groups chats by project and task, keeps them running side by side and stores a
note next to each one.

The name joins *vertukhai*, Russian slang for a prison guard on a watchtower, with *AI*. The agents
work, and the tower keeps an eye on them.

## Why

One agent chat fits in a terminal tab. With five of them you start asking: which chat is
waiting for my permission, where did we discuss that bug, how much of the limit is left,
what was the next step? VertuhAI answers these questions on one screen.

| Without it | With VertuhAI |
| --- | --- |
| Checking tabs to find the chat that stopped | A mark on the waiting chat, and `Alt+W` jumps to it |
| Remembering where something was said | Search in titles, messages and notes of all chats |
| Explaining the task again in a fresh chat | The next chat continues from the saved task state |
| Hitting a limit in the middle of work | Limits of both agents in view, and a handoff to the other one |
| Notes scattered over other apps | A Markdown note in Neovim under each chat |

## Philosophy

1. **The human stays in charge.** Permission prompts reach you unchanged. VertuhAI never
   answers them for you.
2. **The real tools, not a replacement.** It runs the installed CLIs with their own login,
   settings and subscription. It does not call model APIs or store account tokens.
3. **Your data stays local.** No server, no telemetry. History, notes and task states are
   ordinary files on your disk.
4. **Attention is the scarce resource.** The screen shows who works, who is done and who
   waits. Notifications are off until you turn them on.
5. **State lives in files, not in a chat.** A task can outlive a conversation, a context
   window and even the agent that started it.
6. **The keyboard first.** Everything works without a mouse, in the English and Russian layouts.

## Features

- **Chats:** projects and tasks in a tree, pinning, renaming, several live sessions at once,
  previous chats offered after a restart or a crash.
- **Search:** titles at once, messages and notes on demand, matches shown in context.
- **Notes:** one Markdown file per chat, and selected chat text added with one shortcut.
- **Agents:** Claude Code and Codex side by side, running subagents, context size and limits.
- **Project tools:** files, Git status and diff, tests, a shell and new worktrees.
- **Tasks:** continue a task in a fresh chat or hand it over between Claude and Codex.
- **Interface:** English and Russian, your terminal palette, mouse support.

![Search in messages and notes with matches in context](docs/images/search.en.png)

## Install

You need Linux and:

| Program | What for |
| --- | --- |
| [Claude Code](https://code.claude.com/docs/en/overview) | Required. Run `claude` once and sign in |
| [Rust 1.88+](https://rustup.rs) | Required to build |
| Kitty or Ghostty, Python 3 | For the installer and the menu entry |
| Neovim | For notes, viewing output and project tools |
| [Codex CLI](https://developers.openai.com/codex/cli) | Optional, for Codex chats |
| A [Nerd Font](https://www.nerdfonts.com) | Optional, for icons |
| `wl-copy`, `xclip` or `xsel` | Optional, for copying if the terminal does not allow it |

```sh
git clone https://github.com/andrey-losikhin/vertuhai.git
cd vertuhai
./install.sh
```

The first build downloads dependencies and takes a few minutes. Then open **VertuhAI**
from the application menu. The menu entry also passes the Alt keys to VertuhAI, so it is
better than starting `vertuhai` in an ordinary terminal tab.

**Without Kitty and Ghostty** run it in the current terminal: `./run.sh --terminal here`.
If the terminal takes some Alt keys for itself, change its shortcuts.

**Update:** `git pull && ./install.sh`, then reopen the window.

<details>
<summary>Uninstall</summary>

```sh
rm ~/.local/bin/{vertuhai,vertuhai-launch,claude-code-tui,claude-code-tui-launch}
rm ~/.local/share/applications/vertuhai.desktop
rm ~/.local/share/icons/hicolor/scalable/apps/vertuhai.svg
rm -r ~/.local/share/fonts/vertuhai
```

Settings stay in `~/.config/claude-code-tui`, notes in `~/knowledge-base/claude-code-tui`.
</details>

The installer does not change the settings of Claude, Neovim or the terminal. The former
`claude-code-tui` command keeps working as a link, and its settings and notes are used as
they are.

## How to use

1. **Start a chat.** Press `Alt+N`, choose a project directory and press Enter. Chats you
   already had in Claude Code are in the project list on the left; Enter resumes one.
2. **Talk to the agent** as in the ordinary CLI. Permission prompts appear in the chat.
3. **Start another chat** with `Alt+N`. The first one keeps working in the background.
4. **Watch the marks.** `◆` means the chat needs you: an answer you have not read or a
   permission request. `Alt+W` goes to it.
5. **Write a note** with `Alt+M`. It is Neovim: `i` to type, `Esc` then `:w` to save.
6. **Leave** with `Alt+Q`. Next time press `Alt+O`: the first item reopens the last chats.

| Key | Action |
| --- | --- |
| `Alt+1` `2` `3` `4` | Projects, chat, open chats, note |
| `Alt+N` | New chat |
| `Alt+W` | Next chat waiting for you |
| `Alt+F` | Search chats; Tab, then Space also searches messages and notes |
| `Alt+M` | Show or hide the note |
| `Alt+X` | Close the chat; its history remains |
| `Alt+Space` | Task menu |
| `Alt+K` | All commands, notifications and the interface language |
| `Alt+H` | All shortcuts |

**The limits panel** from the screenshots is off by default, because it replaces your own
Claude status line inside VertuhAI. To turn it on, run this and reopen the window:

```sh
mkdir -p ~/.config/claude-code-tui
touch ~/.config/claude-code-tui/usage-enabled
```

The [guide](docs/guide.md) covers every shortcut, saved workspaces, project tools and
[troubleshooting](docs/guide.md#troubleshooting).

## Task flow

![Task menu](docs/images/task-menu.en.png)

The task menu works with a set of commands for Claude Code and Codex: requirements, plan,
test plan, development, review, testing and release readiness, with your approval at the
important steps. The commands are in this repository, in [flow](flow/README.md):

```sh
./flow/install.sh --dry-run   # show what would be installed
./flow/install.sh
```

Then restart Claude Code and start a task: `/z-flow name:t1-fix-login <what to do>`.

**What you get**

- **One command instead of a long prompt.** The flow reads the requirements, looks for
  answers in your code and asks only what it could not find.
- **You approve, it works.** It stops for your approval of the plan and tests, of the
  release and of anything irreversible. It never commits, pushes or deploys on its own.
- **Findings are checked.** Several agents review the code from different angles, and
  another one tries to disprove what they found.
- **Work is not lost.** The stage, decisions and next step are kept in a file, so a task
  continues in a fresh chat or moves between Claude and Codex.

**How it saves tokens**

- A fresh chat starts from a short state file instead of the whole old conversation.
- Instructions are loaded for the current stage, not all at once.
- Code is read by separate agents; only their short answers return to the main chat.
- Most agents use a cheaper model, the expensive one is kept for the hard checks.
- `mode:lite` for small tasks and `/z-ask` for questions do without most of the agents.

A full run with many agents still costs more than a single prompt: use it for tasks where a
mistake is expensive. [More about the flow](flow/README.md).

VertuhAI works without these commands as a chat workspace. The flow prompts are in Russian.

## Moving a task to a fresh chat

**Why.** The agent re-reads the whole conversation on every turn. The longer the chat, the
faster it uses up your limit, and the easier it is for the agent to lose important details.
Starting over by hand means explaining the task again.

**How.** The task state is already in a file, so a new chat only needs a link to it:

| Keys | What happens |
| --- | --- |
| `Alt+Space`, then `D` | The task continues in a fresh Claude chat |
| `Alt+Space`, then `X` | The task continues in a fresh Codex chat |
| `Alt+Space`, then `R` | Codex reviews the task, then Claude gets the review |
| `Alt+Space`, then `A` | One automatic move when the chat gets too long |

**Why it is convenient**

- Two keys instead of retelling the task: the new chat knows the stage and the next step.
- VertuhAI shows the context size and tells you when it is time to move: at 120k
  tokens in Claude and at 80k or earlier in Codex.
- When one agent is close to its five-hour limit, it suggests the other one, so work goes on.
  This needs the limits panel to be on.
- The old chat stays open, and chats of one task are grouped together.

Moving works for tasks that keep a state file, which the task flow does for you. Anything said
only in the chat and not saved to the state does not move.
[Details](docs/guide.md#z-flow-tasks).

## Status and limits

- Early development, version 0.1. Linux only.
- Chats run on your machine inside VertuhAI: closing it stops them. Their history remains
  and can be resumed.
- History, notes and copied chat text are private data. See [SECURITY.md](SECURITY.md)
  and [where files are stored](docs/guide.md#local-data).

## Support

Use the [bug report](https://github.com/andrey-losikhin/vertuhai/issues/new?template=bug_report.yml)
or [feature request](https://github.com/andrey-losikhin/vertuhai/issues/new?template=feature_request.yml)
template. Include the commit, terminal/OS and a minimal reproduction with
sanitized output. Report vulnerabilities via [SECURITY.md](SECURITY.md) and follow
[CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md). See [CHANGELOG.md](CHANGELOG.md) for
implemented changes; open proposals do not commit a release date.

## Development

```sh
./scripts/check.sh
```

The checks cover formatting, Clippy, unit tests and Linux PTY integration tests
using a fake Claude executable and isolated HOME/XDG directories. Real Neovim is
used with `--clean`; tests do not log in to Claude or access user conversations.
See [development instructions](docs/development.md) for dependencies and details.

## Community and license

Use the [issue templates](https://github.com/andrey-losikhin/vertuhai/issues/new/choose)
for bugs and feature requests. Read [CONTRIBUTING.md](CONTRIBUTING.md),
[CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md), and [CHANGELOG.md](CHANGELOG.md).
Report suspected vulnerabilities **privately** using [SECURITY.md](SECURITY.md).

Licensed under [Apache-2.0](LICENSE). See [NOTICE](NOTICE) for attribution.
Claude Code and third-party dependencies retain their own licenses and terms.

VertuhAI is an independent project. It is not affiliated with or endorsed by Anthropic or
OpenAI; Claude, Claude Code and Codex are names of their respective owners.

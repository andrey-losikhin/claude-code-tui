<p align="center">
  <img src="assets/vertuhai.svg" width="480" alt="VertuhAI">
</p>

<p align="center"><b>A watchtower for your coding agents.</b><br>
Many Claude Code and Codex chats in one terminal window, and you always see which one needs you.</p>

<p align="center">
  <a href="README.ru.md">Русский</a> · <a href="docs/guide.md">Guide</a> · <a href="flow/README.md">Task flow</a> ·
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

The name joins *vertukhai*, Russian slang for a watchtower guard, with *AI*. The agents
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
6. **The keyboard first.** Every action has a shortcut, in the English and Russian layouts.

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

## Quick start

### Requirements

- Linux, a UTF-8 terminal, and an installed/authenticated
  [Claude Code CLI](https://code.claude.com/docs/en/overview) on `PATH`.
- Rust **1.88+** and Cargo when building from source.
- Neovim on `PATH` for notes and output viewing.
- Bash and Python 3 for the launcher/desktop installer.
- Optional Ghostty or Kitty for a desktop-menu entry; a Nerd Font improves icons.
- Optional `wl-copy` (Wayland), `xclip` or `xsel` (X11) for copying.
  Without them, copying uses OSC 52 and requires terminal clipboard permission.

### Build and run

```sh
git clone https://github.com/andrey-losikhin/vertuhai.git
cd vertuhai
cargo build --release --locked
./target/release/vertuhai
```

Alternatively, `./run.sh --terminal here` builds and runs in the current terminal.
Use `./run.sh --terminal ghostty` or `--terminal kitty` for a new terminal window.
The first build downloads Rust dependencies. To build with a populated cache
without network access, set `CARGO_NET_OFFLINE=true`.

### Install in the application menu

```sh
./install.sh                         # chooses Kitty, then Ghostty
./install.sh --terminal kitty        # choose explicitly
./install.sh --no-build              # install an existing release build
```

The installer writes the `vertuhai` command and its launcher to `~/.local/bin` and a **VertuhAI**
desktop entry to `${XDG_DATA_HOME:-~/.local/share}/applications`. Opening that
entry runs the installed binary without Cargo. Re-run the installer after
updating sources; close and reopen existing TUI windows to use the new build.
Claude authentication and terminal/Neovim configuration are not modified.

The former `claude-code-tui` command keeps working as a link. Settings and notes stay in
their existing `claude-code-tui` directories, so nothing has to be moved.

### First steps

| Key | Action |
| --- | --- |
| `Alt+N` | New chat in a project directory |
| `Alt+W` | Next chat waiting for you |
| `Alt+F` | Search chats |
| `Alt+M` | Note of the chat |
| `Alt+Space` | Task menu |
| `Alt+K` | All commands, including the interface language |
| `Alt+H` | All shortcuts |

The [guide](docs/guide.md) describes every shortcut, saved workspaces, project tools and
troubleshooting.

## Task flow

![Task menu](docs/images/task-menu.en.png)

The task menu works with a set of commands for Claude Code and Codex: requirements, plan,
test plan, development, review, testing and release readiness, with your approval at the
important steps. The commands are in this repository, in [flow](flow/README.md):

```sh
./flow/install.sh --dry-run   # show what would be installed
./flow/install.sh
```

VertuhAI works without them as a chat workspace. The flow prompts are in Russian.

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

<img src="assets/vertuhai.svg" width="420" alt="VertuhAI">

# Claude Code TUI

[![CI](https://github.com/andrey-losikhin/claude-code-tui/actions/workflows/ci.yml/badge.svg)](https://github.com/andrey-losikhin/claude-code-tui/actions/workflows/ci.yml)
[![CodeQL](https://github.com/andrey-losikhin/claude-code-tui/actions/workflows/codeql.yml/badge.svg)](https://github.com/andrey-losikhin/claude-code-tui/actions/workflows/codeql.yml)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)

A local terminal workspace for the **Claude Code CLI**: organize chats by project,
switch between running sessions, and edit per-chat Markdown notes in Neovim.

[Русский README](README.ru.md) · [Architecture](docs/architecture.md) ·
[Contributing](CONTRIBUTING.md) · [Security](SECURITY.md) ·
[Changelog](CHANGELOG.md) · [Maintenance](docs/maintenance.md)

> **Early development:** Linux is the supported platform and the interface is
> currently in Russian. The application launches your installed `claude` CLI;
> it does not replace its authentication, permission prompts or subscription.
> This is an independent project, not an Anthropic product.

## Features

- Collapsible project groups, search, pinned chats and local renaming.
- Live titles from Claude's `/rename`, including already open sessions.
- Bursts of typing share redraws. The TUI waits up to 150 ms for Claude to finish a synchronized repaint.
- Multiple independent Claude PTYs; switching keeps other sessions running.
- New-chat directory picker with a filesystem browser starting at `$HOME`.
- Neovim notes below the chat, stored as ordinary Markdown in a knowledge base.
- Chat-only mouse selection: release the button to copy the selected text.
- View the active chat's screen and retained scrollback in Neovim.
- Terminal palette, native CLI colors, mouse navigation and Cyrillic shortcuts.
- CLI event statuses and unread background replies; optional desktop/sound alerts.
- Chat-title search and switching, command palette, optional message/Markdown search.
- Knowledge-base catalog and selected chat fragments added to Neovim notes.
- Drag-to-resize panels, saved proportions, sidebar toggle and maximized chat.
- Desktop-menu installation for Ghostty or Kitty.

The TUI does not call Anthropic's API or store account tokens. The chat border shows elapsed prompt time and up to three active agents from CLI hooks.
Run `CCT_USAGE=1 claude-code-tui` to show the active model, session reasoning effort, context and five-hour and weekly
usage when provided. This replaces the CLI statusLine for these sessions only.
Create an empty `usage-enabled` file next to `config.json` to enable it across launches. `CCT_USAGE=0` overrides the file and keeps your own statusLine. Reset dates and times use the local time zone when provided by the CLI. Missing values in the sidebar appear as —.

Limits for Claude and Codex are shown together, even with no chat open. Each agent has its own section and color. Both percentages show how much of the limit is used and turn red from 90%. The time left until the reset is shown next to them, with the date in a wide panel. The last known Claude values are kept in `limits.json` next to `config.json`; Codex values come from its history. Once a window resets, its percentage becomes — until new data arrives. Short terminals show one line per agent.

## Requirements

- Linux, a UTF-8 terminal, and an installed/authenticated
  [Claude Code CLI](https://code.claude.com/docs/en/overview) on `PATH`.
- Rust **1.88+** and Cargo when building from source.
- Neovim on `PATH` for notes and output viewing.
- Bash and Python 3 for the launcher/desktop installer.
- Optional Ghostty or Kitty for a desktop-menu entry; a Nerd Font improves icons.
- Optional `wl-copy` (Wayland), `xclip` or `xsel` (X11) for copying.
  Without them, copying uses OSC 52 and requires terminal clipboard permission.

## Build and run

```sh
git clone https://github.com/andrey-losikhin/claude-code-tui.git
cd claude-code-tui
cargo build --release --locked
./target/release/claude-code-tui
```

Alternatively, `./run.sh --terminal here` builds and runs in the current terminal.
Use `./run.sh --terminal ghostty` or `--terminal kitty` for a new terminal window.
The first build downloads Rust dependencies. To build with a populated cache
without network access, set `CARGO_NET_OFFLINE=true`.

## Install in the application menu

```sh
./install.sh                         # chooses Kitty, then Ghostty
./install.sh --terminal kitty        # choose explicitly
./install.sh --no-build              # install an existing release build
```

The installer writes a binary/launcher to `~/.local/bin` and a **Claude Code TUI**
desktop entry to `${XDG_DATA_HOME:-~/.local/share}/applications`. Opening that
entry runs the installed binary without Cargo. Re-run the installer after
updating sources; close and reopen existing TUI windows to use the new build.
Claude authentication and terminal/Neovim configuration are not modified.

## Keyboard and mouse

Global Alt shortcuts work from an active chat and use the equivalent Russian
keyboard keys. The Ghostty/Kitty launchers override Alt+1…4 and Alt+6 tab bindings for
this application window so the keys reach the TUI in either keyboard layout. The Kitty launcher
also releases Alt+letter bindings used by the TUI, except Alt+V. For `--terminal here`,
existing terminal/window-manager bindings can still intercept them.

| Key | Action |
| --- | --- |
| `Alt+1 / 2 / 3 / 4` | Projects / dialogue / open sessions / note (creates or shows it) |
| `Alt+←/→/↑/↓` or `Alt+Shift+H/J/K/L` | Move between panels according to their position |
| `Alt+6` | New Codex chat in a directory you choose |
| `Alt+Space → N` | Choose an agent (D for Claude, X for Codex, or Tab and Enter), then a directory |
| `Alt+N` / `Alt+Т` | New chat: select a project directory |
| `Alt+O` / `Alt+Щ` | Named workspace session manager |
| `Alt+S` / `Alt+Ы` | Chat search: open and recent chats |
| `Alt+J` / `Alt+О` | Return to the previous chat |
| `Alt+PageUp / PageDown` | Previous / next open chat |
| `Alt+W` / `Alt+Ц` | Next open chat waiting for you: an unread reply (`◆`) or a permission request |
| `Alt+K` / `Alt+Л` | Searchable command palette, including desktop and sound notifications (both off by default) |
| `Alt+H` / `Alt+Р` | All TUI shortcuts grouped by section. Type to search them. The footer shows the main keys of the focused panel. |
| `Alt+Z` / `Alt+Я` | Collapse all projects |
| `Alt+F` / `Alt+А` | Search chats by title; optionally include message/note text |
| `Alt+L` / `Alt+Д` | Knowledge-base note catalog |
| `Alt+E` / `Alt+У` | Append the last Claude-pane selection to the active note |
| `Alt+U` / `Alt+Г` | Hide/show the sidebar |
| `Alt+D` / `Alt+В` | Maximize/restore the chat |
| `Alt+X` / `Alt+Ч` | Stop only the active chat and return to projects. A chat that is still working asks for confirmation. |
| `Alt+M` / `Alt+Ь` | Create/show/hide the active chat's Neovim note |
| `Alt+Y` / `Alt+Н` | Toggle agent accents (orange for Claude, mint for Codex) or restore the terminal palette. With a chat open, the focused panel border always uses the agent color. The choice is saved. |
| `Alt+I` / `Alt+Ш` | Toggle the agents sidebar. With `CCT_USAGE=1`, limits appear above Projects independently when space permits. |
| `Alt+G` / `Alt+П` | Files and Git in the right sidebar |
| `Alt+P` / `Alt+З` | Project tools in Neovim (active chat) |
| `Alt+B` / `Alt+И` | View only the active chat's output in Neovim |
| `Alt+V` / `Alt+М` | Alias for output viewing if the terminal passes it through |
| `Alt+C` / `Alt+С` | Toggle TUI selection versus forwarding drags to CLI/Neovim |
| `Alt+Q` / `Alt+Й` | Exit; asks first if a chat is still working, Neovim asks about unsaved notes |
| `↑/↓`, `←/→`, `Enter` | Select chats, collapse/expand projects, open a chat |
| `/` or `f`, `r`, `p`, `m` | Search, rename, pin, set a model override for the selected chat’s agent (Claude by default) |
| `o`, `x`, `u` | Resume the selected chat, hide the project from the list, bring back the project just hidden (any hidden project: Alt+K, “скрытые”) |
| `h/j/k/l` (`р/о/л/д`) | Same as ←/↓/↑/→ in Projects, open sessions, the new chat window and the search preview |
| `Ctrl+J / Ctrl+K` | Down / up where letters type text: popups, search and help. In search results and preview, `Ctrl+H / Ctrl+L` are ←/→ |
| `r` in open sessions | Rename the selected running chat |
| `?` in the sidebar | Show help |

Expanded project folders initially show up to 10 chats or task groups in the existing pinned/
recent order. Select “Показать ещё” with Enter or click it to reveal the next 10;
“Показать меньше” returns to the first 10. Collapsing a project resets its limit.
Sidebar search shows all matching chats, regardless of this limit. Alt+Z/Я
collapses every project and resets the expanded batches. The sidebar itself
continues to scroll with arrows or the mouse wheel.

When chats of several projects are open, the open sessions panel groups them by project,
then by z-flow task; chats without a task go last under “без задачи”. A project heading
shows how many chats are open and how many wait for you (“ждут 1”); Alt+W/Ц goes to the
next one. Alt+PageUp/PageDown and the live previews follow the same order.

Popups use typing to filter, `↑/↓` to select, `Enter` or a mouse click to open,
`Esc` to cancel. Global keys remain available inside them. Drag the vertical
sidebar border, the projects/open-chats border or the chat/note border to resize;
proportions persist. A thick border and inverted heading mark the focused panel. Panel titles show numbers 1…4; use Alt with the number to focus a panel.
The palette uses the same action registry as the shortcuts popup.

Neovim cursor shapes follow its `guicursor` setting, including block/bar changes
between Normal and Insert modes. Shape changes are tracked per child PTY and
restored when focus changes; the terminal default is restored on TUI exit. A
terminal supporting DECSCUSR is required. If your Neovim config disables
`guicursor`, it will not request mode-specific shapes. Super+Space is reserved
for desktop keyboard-layout switching and is ignored by TUI input, so it cannot
insert `<D-Space>` into notes or prompts. Other modified keys remain forwarded.

### Saved workspaces

Alt+O opens the manager from Claude, Neovim or a sidebar. Save a named set of
open chats, the active chat, visible notes, model override and pane layout.
Select a saved name to restore, rename or delete its snapshot. The manager also
updates the current snapshot and offers save-and-close or close without updating.
Closing or restoring asks for confirmation because running CLI jobs will stop.
Dirty note editors use Neovim's save/discard/cancel dialog; Alt+arrows cancels the
pending workspace operation. Restore restarts CLI processes with their UUIDs and
saved histories; it does not suspend or recover a running task or unsent input.
Chats with no saved transcript start with their existing UUID. Missing project
directories are reported before current chats are closed. Launch failures are
reported, and the snapshot remains available for retry. Deleting a snapshot does
not delete Claude history or Markdown notes. Snapshots are local XDG config data.

The chats open at exit are remembered without saving. The next start shows how many
there are, and the first item of Alt+O resumes them next to the current ones. Nothing
starts by itself. The offer also survives a crash; chats you closed are not offered.
Several windows can be used at once: each keeps its own list of open chats, and
settings changed in one window are not overwritten by another.

Status comes from additive command hooks supplied to each CLI via `--settings`.
The TUI never emits permission decisions or writes your Claude settings. If hooks
are disabled by policy, the status stays unknown. `◆` marks a background reply or
request for attention and clears when the chat is shown in the dialogue panel.
Desktop alerts require `notify-send`; both alert options are opt-in and saved.
Notifications name the agent, the project folder and the status, never the chat title or text. The private local hook socket is removed on
normal exit; hook payload text is neither persisted nor forwarded to it.

### z-flow tasks

Alt+N defaults to Claude. For Codex, install `codex` on PATH. Each CLI handles its own login and permission prompts. Codex history comes from `$CODEX_HOME/sessions` (usually `~/.codex/sessions`). Restoring a new thread requires its open rollout file to be visible via Linux /proc. Five-hour and weekly limits appear when token_count provides them.

The installed Kitty launcher shows the Claude logo and the OpenAI mark for Codex ([credits](assets/cct-agents.LICENSE)). Other terminals and launchers without the CCT Agents font show agent names.

`Alt+Space → D` continues a task in Claude and `Alt+Space → X` in Codex. Switching agents passes a reference to the task state without copying the conversation. When Codex resumes from a shared `.docs/tasks/<slug>/flow-state.md`, the prompt also includes a short snapshot of the current stage, gate, artifact and next action when available. The file remains authoritative. Supported files are `.docs/tasks/<slug>/flow-state.md` and `.docs/tasks/zc-<slug>/state.md`. When both exist, the TUI shows when each was modified and asks which one to continue from. The choice is not remembered, and Esc cancels the launch.

`Alt+Space → Shift+D` (Claude) or `Shift+X` (Codex) first opens a window for your message: an approval, an external review or what else to check. It is sent together with the continuation command. Pasted text keeps its line breaks, up to 100 KiB in total. Alt+Enter or Ctrl+J starts a new line, Enter launches the chat and Esc cancels. An empty message works like plain D or X.

`Alt+Space → R` starts an external review: a fresh Codex chat reads `.docs/tasks/<slug>/review-handoff.md` and writes its answer to `external-review-<N>.md` next to it. When Codex is done, the footer shows “ревью готово” (review ready). Press the same keys again to open a fresh Claude chat with `/z-flow <slug> | review:<file>`. Your z-flow prepares the handoff file; without it the TUI only shows a hint. A third and later round asks for confirmation. After a TUI restart, press R in the Codex chat: it hands over the latest review file.

**Alt+Space → T / Е** opens live chat previews. Space toggles full-width preview. Use `j/k` (`о/л`) down/up, `gg` (`пп`) first, `G` (`П`) last, `u/d` (`г/в`) up/down ten, optionally with Ctrl. `l` (`д`) or Enter activates the chat. `x` (`ч`) or Delete closes it immediately. Closing the active chat activates a neighbour. `h/q` (`р/й`) or Esc leaves the panel.

Press **Alt+Space**, then choose a menu key. You can keep Alt held while choosing. In Projects, Space alone also opens it. If the desktop intercepts Alt+Space, use Alt+5. Esc cancels. Ordinary spaces still type in Claude and search, and Neovim keeps its own mappings.

| Key after prefix | Action |
|---|---|
| D / В | Continue in a fresh Claude chat |
| X / Ч | Continue in a fresh Codex chat |
| R / К | Review the task in Codex, then hand the review to Claude |
| Shift+D / Shift+X / Shift+R | Same, with your own message added |
| S / Ы | List tasks |
| A / Ф | Toggle one-shot transfer for the active chat |
| B / И | Bind the chat to a task or remove the binding |
| F / А in search | Toggle task filter |
| C / С in search | Copy continuation command |

Task headers show the chat count, the task stage and the context size of the latest chat that reported one. Tree branches end at the last chat in each group. Enter on a sidebar task folds or expands its chats. `Alt+Space → D` starts a fresh interactive chat in the selected task's directory (active chat in the dialogue pane). The original stays open. `Alt+Space → S` lists detected tasks, stages and chat counts. Enter opens actions, read-only Markdown snapshots (up to 512 KiB) and chat history. These keys leave Neovim alone.

`Alt+Space → B` binds a chat to a task from its project's `.docs/tasks`: the one selected in Projects, otherwise the active one. A manual binding overrides the detected task and survives restarts. “Отвязать” (unbind) restores the detected task.

`Alt+Space → A` arms or cancels one automatic transfer, normally to the same agent. Switching chats cancels it. Claude warns at 120k input tokens and transfers at 170k. Codex uses 80k and 120k, capped at 55% and 75% of the known context window respectively. Transfer requires a newly completed response, an explicit saved-state handoff and a fresh state file with a next action. For manual continuation, check the state and choose D or X after the prefix.

Once the current agent has used at least 90% of its five-hour limit, the hint offers the other agent and an armed transfer opens it without waiting for the token threshold. If the other agent is also near its five-hour limit, has used up its weekly one or is not installed, the agent does not change. This requires usage display to be enabled. If a task has two state files, the transfer is cancelled with a status message. A chat started with the text “Продолжи задачу …” may not produce the exact handoff phrase. Continue manually in that case.

In Alt+F or Alt+S, `Alt+Space → F` toggles the selected project and z-flow task filter, clearing the query. `Alt+Space → C` copies the selected agent’s continuation prompt for manual use in a fresh chat. The latest recognized user command takes priority. Without one, the TUI uses an explicit saved-state handoff or a Write/Edit call for this project’s `.docs/tasks/<slug>/flow-state.md`. Conflicting hints leave the chat ungrouped. Titles are preserved.

Alt+F and Alt+S share the same table and start with **chat titles only**, including open chats that have no saved
transcript yet. Click the checkbox “По всему содержимому”, or press Tab then
Space, to include saved messages and notes. Results are grouped into one table
row per chat: project, title, match count, note icon ✎ and a short match excerpt.
Columns adapt to the terminal width; arrows and PageUp/PageDown scroll results.
A click selects a row; Enter opens/resumes its chat, including from a content match.

Tab cycles query → checkbox → results → note preview (when open). In the results,
N or Russian Т opens the selected chat's saved Markdown note **inside search**.
The query, scope and selected row remain intact. In the query field, these keys
still type normally. Scroll the preview with arrows/PageUp/PageDown or the mouse
wheel; Esc closes the preview first, then the search. In the results, → shows the
matches found in messages and notes with the neighbouring messages; ← and → switch
between matches of the chat. Preview is read-only and
bounded to 256 KiB; unsaved Neovim changes are not included. Notes without a known
chat remain accessible through the separate Alt+L catalog.

Opt-in content search runs in a cancellable worker over top-level user/assistant text and saved
Markdown. Tool payloads and subagent records are excluded. Limits: 200 results,
5 seconds, 32 MiB per file, 1 MiB per record; skipped/limited work is shown in the
popup. Results open the associated chat and a read-only Neovim view positioned
at the match. A note result opens the saved file; unsaved editor text is not searched.
The note catalog opens associated notes in their existing editor; notes without
history are available in a read-only viewer. Selections are cleared when switching chats. `Alt+E` appends a Markdown quote to
the current note, preserving an existing dirty buffer; use `:w` to save it.

Drag with the left mouse button **inside the chat** to select across lines. The
selection stays within the chat viewport, including when the pointer crosses a
panel boundary. Releasing the button copies the text automatically. Sidebar
clicks still select projects/chats; the wheel scrolls the focused viewport.

Ctrl+left-click a visible project file path in chat (e.g. `src/main.rs:42` or `src/main.rs#L42`) to edit it in Neovim with your own configuration. Use `:wq` to save and return or `:q` to close an unchanged file. Only existing files inside the active project are opened. Hidden link targets are not available.

Double-click a word or triple-click a paragraph to copy it. Click ⧉ on the right
border to copy a visible quote, fenced code block or consecutive numbered code
lines (`1 │ …`). Copied text flashes for half a second. Shift-drag preserves the
displayed line breaks and quote bars if your terminal forwards Shift to the TUI.

Use `:w`, `:wq` and other normal Neovim commands in notes. In output viewing,
`:q` or `Alt+B` returns to the workspace. The output file is a temporary plain
text snapshot of the Claude PTY (current screen plus up to 2,000 retained
scrollback rows), **not** the full conversation archive or the outer terminal.
If Kitty maps `Alt+V` to its own scrollback plugin, use `Alt+B`.

`Ctrl+C` belongs to Claude and may only interrupt a request; use `Alt+X` to close
its session. Modified CLI keys, including `Shift+Enter`, are preserved when the
outer terminal reports the modifiers. Function keys are forwarded to the CLI.

### Project tools

Use Git tabs only in trusted repositories. Git can run configured filters.
Alt+G toggles the right sidebar. Click Files to browse folders and open a
file in Neovim (`:q` to return), Git for status, Diff for unstaged changes or
Index for staged changes. Click again to refresh and scroll with the wheel.
The panel shows up to 1000 directory entries or 4000 Git lines (256 KiB).
Drag the left edge to save its width. Alt+I replaces it with the monitor and
shows TUI frame rate, CPU and resident memory in the footer, excluding children.

In the Alt+N list select a trusted Git repository root and press Alt+W to create
a branch and sibling directory named `cct-<UUID>` from HEAD and start a chat
there. Uncommitted edits stay in the original directory. Esc during creation
leaves Git running without starting a chat. Check `git worktree list`.
The branch and directory remain on disk. Enter starts a regular chat.

Alt+P opens or hides a separate clean Neovim for each chat. Tabs, shells and
tests keep running in the background. Other keys go to Neovim. Before closing
the chat or switching workspaces, save with `:wa`, exit shells and use `:qa`.
Alt+O and Alt+Q bring back remaining project editors one at a time.

In normal mode press Space followed by a digit. Use `Space 1` for the file tree (Enter opens a file), `Space 2` for Git status,
`Space 3` for unstaged diff and `Space 7` for staged diff. `Space 4` opens a command prompt for tests
(e.g. `cargo test`, then Enter). `Space 5` starts a shell. Use `gt` / `gT` between tabs
and Ctrl+\ then Ctrl+N to leave terminal input. Commands use Neovim's
`:terminal` syntax. Run commands only in trusted projects.

`Space 6` lists worktrees. `Space 8` prepares `git worktree add -- ` for a new path. Enter
a path such as `../topic` and press Enter to create it, or Esc to cancel.
After `:qa`, select that folder in Alt+N for a separate chat. Worktrees remain
on disk. Saved workspaces retain the TUI layout, not Neovim tabs or shell jobs.

## Troubleshooting

| Symptom | What to check |
| --- | --- |
| Installed window still uses old controls | Re-run `./install.sh`, close the old TUI and reopen **Claude Code TUI**. |
| Alt+1…4, Alt+6 or an Alt+letter key triggers a terminal action | Use the desktop launcher or `./run.sh --terminal ghostty` / `kitty`; these supply window-specific overrides. Direct launches inherit terminal bindings. Check window-manager shortcuts too. |
| Chat status remains unknown | Status needs Claude command hooks; managed policy, disabled hooks or CLI compatibility can prevent events. The TUI does not override that policy. |
| A search result is missing | Search reads saved text/Markdown, excludes tools/subagents and unsaved buffers, and reports skipped files and bounds in the popup. |
| System rustc fails before compilation | run/install try an already installed rustup stable. A working toolchain is required; scripts do not repair system libraries or silently download a fallback. |

## Support

Use the [bug report](https://github.com/andrey-losikhin/claude-code-tui/issues/new?template=bug_report.yml)
or [feature request](https://github.com/andrey-losikhin/claude-code-tui/issues/new?template=feature_request.yml)
template. Include the commit, terminal/OS and a minimal reproduction with
sanitized output. Report vulnerabilities via [SECURITY.md](SECURITY.md) and follow
[CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md). See [CHANGELOG.md](CHANGELOG.md) for
implemented changes; open proposals do not commit a release date.

## Local data

| Data | Location |
| --- | --- |
| Claude session history (read by TUI) | `~/.claude/projects/**/*.jsonl` |
| TUI projects, pins, overrides and collapsed groups | `${XDG_CONFIG_HOME:-~/.config}/claude-code-tui/config.json` |
| Per-chat notes | `~/knowledge-base/claude-code-tui/notes/<session-id>.md` |
| Output-viewer snapshots | System temporary directory; mode `0600`, removed on close |

Legacy notes from the XDG data directory are copied on first open without
replacing existing documents. Closing a chat never deletes its history/notes.
A forcibly terminated TUI may leave a temporary snapshot; treat local history,
notes, snapshots and copied chat text as private data. See [SECURITY.md](SECURITY.md).

## Development

```sh
./scripts/check.sh
```

The checks cover formatting, Clippy, unit tests and Linux PTY integration tests
using a fake Claude executable and isolated HOME/XDG directories. Real Neovim is
used with `--clean`; tests do not log in to Claude or access user conversations.
See [development instructions](docs/development.md) for dependencies and details.

## Community and license

Use the [issue templates](https://github.com/andrey-losikhin/claude-code-tui/issues/new/choose)
for bugs and feature requests. Read [CONTRIBUTING.md](CONTRIBUTING.md),
[CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md), and [CHANGELOG.md](CHANGELOG.md).
Report suspected vulnerabilities **privately** using [SECURITY.md](SECURITY.md).

Licensed under [Apache-2.0](LICENSE). See [NOTICE](NOTICE) for attribution.
Claude Code and third-party dependencies retain their own licenses and terms.

# Architecture

Claude Code remains an independent CLI process. The TUI manages PTYs and local
UI state, preserving Claude's authentication and permission prompts.

```mermaid
flowchart LR
  T[Outer terminal] --> E[Event loop / main.rs]
  E --> A[Sidebar and config / app.rs]
  E --> P[PTY manager / pty.rs]
  P --> C[Claude CLI processes]
  C --> O[Observational hook subprocess]
  O --> U[Private Unix socket]
  U --> E
  P --> V[Neovim output viewer]
  E --> N[Notes manager / notes.rs]
  N --> P2[Neovim note PTYs]
  H[Claude JSONL history] --> S[sessions.rs]
  S --> A
  A --> F[Background full-text search]
  H --> F
  F --> R
  A --> R[Ratatui rendering / ui.rs]
  P --> R
  P2 --> R
```

## Modules

| Module | Responsibility |
| --- | --- |
| `events.rs` | Private local hook transport, activity states and notification worker |
| `commands.rs`, `workspace.rs` | Shared action registry and fuzzy modal navigation |
| `search.rs` | Cancellable bounded transcript/Markdown search worker |
| `chat_search.rs` | Title-first chat table, grouped content hits and inline saved-note preview |
| `main.rs` | Startup, event loop, launching chats, clipboard, temporary snapshots |
| `runtime.rs` | State of the running TUI, input steps, chat search refresh, hook events, drawing |
| `app.rs` | Project rows, selected IDs, local overrides, live-state reconciliation |
| `open_chats.rs` | Order and headings of open chats: project, then z-flow task |
| `pty.rs` | Child processes, vt100 screens, resizing, input encoding and selection |
| `sessions.rs` | History scan, latest customTitle/aiTitle, task stages, incremental log cache |
| `new_chat.rs` | Modal project selection and directory browsing |
| `notes.rs` | Markdown files, migration and per-session editor visibility |
| `config.rs` | XDG JSON configuration and replacement writes |
| `i18n.rs` | Interface language and the `tr!` / `trf!` macros holding both texts |
| `theme.rs`, `ui.rs` | Terminal palette, layout, panels and cursor placement |

## Sessions and titles

New chats receive a UUID passed with `claude --session-id=<id>`. Existing chats
use `claude --resume=<id>`. PTYs are keyed by session ID; selecting a running
session reuses its process. Open entries appear before Claude writes history.
Closing a PTY removes it from the open list but leaves persisted history/notes.

The first history scan runs in the background: the window opens at once and saved
chats appear when it ends. Restoring a named workspace waits for it.

History is polled every two seconds outside modal/text input and after process
completion. The selected transcript path is retained so search uses the same
file as the sidebar when duplicate IDs exist. Selected rows are reconciled by session ID. The last nonempty
`customTitle` takes priority over `aiTitle`; a changed CLI custom title clears an
older TUI-local override. Local titles otherwise stay in the TUI configuration.

## Input and selection

Only active PTY output requests an immediate repaint. Queued keys share a frame
for up to 16 ms. DEC mode 2026 holds the last visible viewport and cursor
while the child repaints. Other panels and input continue, with a 150 ms fallback
for a missing end marker. The outer synchronized update wraps only the draw.

Exact Alt shortcuts belong to the TUI; modified native CLI keys are encoded for
the PTY. Keyboard enhancement and paste/mouse modes are restored on exit.
Each vt100 screen tracks the child PTY’s DECSCUSR cursor shape.
After rendering, the outer terminal receives the focused child's shape through
Crossterm; modal/sidebar focus and exit restore the terminal default. No raw child
escape sequences are replayed. Super+Space events are consumed before modal and
child routing because desktop layout switching may also deliver an enhanced key.
Mouse coordinates are translated to child viewport coordinates. Alt+1…4 panel
selection precedes modals, the output viewer and both child input paths. Scoped
launcher overrides make Ghostty/Kitty tab bindings deliver panel keys; direct
terminal launches cannot bypass external bindings.

A left drag snapshots only the active child screen, clamps endpoints to its inner
viewport and highlights with terminal-color inversion. Release copies selected
rows via a clipboard helper or OSC 52. It never scrapes the outer terminal.
The output viewer independently snapshots the active Claude screen and retained
scrollback into a private temporary file and opens it in a dedicated Neovim PTY.

## Notes and lifecycle

Notes live in `~/knowledge-base/claude-code-tui/notes/<session-id>.md`.
Existing XDG notes are copied on open without overwrite. Hidden editor PTYs keep
unsaved buffers; visibility follows the active chat. Exiting asks Neovim editors
to `:confirm qall` and waits for them. Output-viewer snapshots are disposable;
normal close removes them. A closed chat leaves the list at once while a worker stops
its process; reopening the same chat and exiting wait for that worker. See [security boundaries](../SECURITY.md).

## Activity, search and layout

Each Claude PTY receives additive observational hooks via inline `--settings`.
The hook subprocess sends session/event/notification/prompt identifiers and agent ID/type to
an instance-private Unix datagram socket. No decision output or user settings
writes occur. Only currently running registered session IDs update activity.
Unknown status is retained when hooks do not fire. Unread markers clear when
an unobscured dialogue is shown. Notification subprocesses run on a bounded
worker and have a two-second timeout.

Workspace popups intercept input ahead of child PTYs; commands and help share
one registry. Alt+F stores a chat-search state in its popup: title matching runs
on session metadata without reading transcripts; an opt-in scope enables the
existing background worker. Hits are merged by UUID into one selectable chat row.
Enter targets the real CLI session, never a snippet editor. Query, scope, table
selection/offset and preview focus remain in the same popup. Note preview reads
at most 256 KiB, strips terminal controls and never writes to Markdown or Neovim.
The existing worker reads only saved message text and Markdown in a cancellable
worker with explicit bounds, keeping snippets in memory. Up to four threads share
a five-second limit; a file gives at most 20 hits, and a record over 1 MiB is
skipped alone. Note append operations use the running editor buffer when present.
Layout percentages live in XDG
config; maximizing is temporary and does not replace saved proportions.

## Named workspace lifecycle

`saved_workspaces.rs` stores bounded named snapshots in the existing private XDG
configuration: chat UUID/project/title/transcript references, active UUID, visible
notes, model override, focus and layout. No transcript or editor-buffer copies are
stored. Configuration failures roll back in-memory snapshot edits.

The manager uses the shared popup routing and Alt+O/Щ registry action. Closing or
restoring is confirmed first, then waits for all Neovim editors to complete
`:confirm qall`. CLI PTYs are stopped only after that barrier. Global focus keys
cancel the pending action; quitting cancels it before requesting application exit.
Restore preflights directories/UUIDs, launches CLI PTYs with resume for existing
transcripts (session-id for fresh chats), reopens notes and selects the saved UUID.
Partial launch failures leave the snapshot available and report individual errors.
Three mouse dividers persist sidebar width, left-panel split and chat/note split;
a zero left split retains the previous six-row open-chats layout for old configs.

## Project tools and scheduling

A bounded input channel and PTY readers wake the UI thread. A 50 ms fallback
services hooks, async results and synchronized frame expiry. Only the main
thread owns terminal rendering. The monitor samples Linux process counters.
`project.rs` accepts one sidebar read at a time and discards stale results.
Project editors use a separate PTY manager keyed by chat ID. Hiding clears
the active editor without killing jobs. Exit revisits hidden editors before
note confirmation. Alt+W creates a persistent worktree in a worker. Only the
waiting picker can consume its result and start a new CLI.

## Codex

Codex runs in its own PTY. The history scanner reads local rollout JSONL and namespaces thread UUIDs with codex-. Pending threads bind through open file descriptors under /proc. Resume passes only the native UUID. Claude hook settings and model arguments stay with Claude. Messages and subagent activity are read from both dedicated events and item_completed records (Codex 0.177+). A flow name comes from the command, then from an existing `.docs/tasks` folder named by its first word, then from unambiguous state writes. A manual binding from `session_flows` in the config overrides all of these.

## Limits and incremental reads

Claude limits arrive through the statusLine hook and are merged into `limits.json` per window: the later reset wins, then the higher percentage. Codex limits are recomputed from the scanned rollouts.

The history cache keeps the parser state after the last complete line of each log. When a log grows, only the new bytes are read. A truncated or replaced file, a changed tail or binding causes a full read. A log with the same size, time and inode is not opened. An unfinished last line is parsed on a copy of the state.

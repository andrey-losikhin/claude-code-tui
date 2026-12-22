# Changelog

Notable changes are recorded here using the [Keep a Changelog](https://keepachangelog.com/en/1.1.0/)
format. Versions follow [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Changed

- Show the active project before the chat title in the header and open chats list.

- Tint usage values and the active chat cursor orange with Alt+Y. Restore the default cursor color when leaving the chat.

- Align usage bars with gray unfilled blocks and add a persistent focus-only orange accent toggle (Alt+Y).

- Highlight the focused panel with a thick border and reversed heading, and bold selected rows.

- Replace project function keys with Space then 1–8 in Neovim and Alt+W in the chat picker.

### Added

- Show the active model, reasoning effort and compact usage bars with local reset times above Projects independently of the Alt+I agent sidebar.

- Alt+P opens project files, Git views, tests, shell and worktree commands in Neovim.
- Browse files and Git changes with Alt+G, resize the sidebar and hide per-chat project terminals with Alt+P.
- Start a chat in a new Git worktree with Alt+W in the project picker.
- Wake on PTY output and input, show TUI FPS, CPU and memory with Alt+I.
- Show prompt duration and live subagents, optional CLI usage metrics and status-specific desktop alerts.

- Spell checking (English, plus Russian when `ru.utf-8.spl` is installed) in note editors.

### Fixed

- Coalesce redraws during keyboard bursts and honor synchronized Claude output across PTY reads.
- Heavy chats no longer look frozen or flicker: larger PTY parsing budget, no idle
  wait while output is queued, and each redraw is wrapped in synchronized update.
- PTY input is written on a dedicated thread, so a child that stops reading cannot
  freeze the UI; DSR/DA terminal queries are answered; closing a chat or exiting
  terminates the whole process group (SIGTERM, then SIGKILL); the screen redraws
  only when output, input or a 250 ms tick changes it.
- Preserve child DECSCUSR cursor shapes per PTY and apply the focused editor/CLI
  shape; reset the terminal default on focus changes and exit.
- Ignore desktop Super+Space layout switching in TUI input instead of forwarding
  it to Neovim as `<D-Space>` or inserting a space in a popup.

- Continuous PTY output has a bounded per-frame parsing budget; active chats
  render first and background queues are serviced fairly without dropping data.
- Adjacent terminal cells with identical styling share text spans to reduce
  allocation and rendering overhead.

- Install/run scripts detect a broken system compiler and use an installed
  rustup stable toolchain, without changing the shell PATH or system packages.

- History scanning runs off the rendering thread; live CLI frames are refreshed
  at a 16 ms poll interval without waiting for filesystem scans.

- New chats enter their project group in activity order immediately.
- Native renaming before the first prompt updates open chats and survives restart
  using the saved session-to-directory mapping, even when history has no cwd yet.
- Project metadata is recognized after large startup records.

### Changed

- Alt+F and Alt+S share title-first chat search, with an opt-in content checkbox and one
  responsive table row per chat grouping message/note hits. Enter opens the chat.
- Show note markers and a bounded inline read-only Markdown preview on N/Т from
  results; retain query, scope and selection while viewing and closing a note.

- Public docs cover hook/search/notification boundaries, terminal overrides,
  troubleshooting and maintainer merge/release gates.
- English and Russian feature/control documentation is synchronized.

### Added

- Project folders initially show 10 chats with mouse/Enter “Show more” batches
  and “Show less”. Collapsing resets the batch; sidebar search reveals all matches.

- Named workspace manager (Alt+O/Щ): save/update, restore, rename, delete and
  close sets of chats with Neovim unsaved-buffer confirmation. History and notes
  remain intact when a snapshot is removed.
- Compact 1…4 number labels on panel titles and a draggable projects/open-chats divider;
  all three pane proportions are persisted and included in workspace snapshots.

- Global Alt+1…4 panel selection before CLI/editor/modal input, with scoped
  Ghostty/Kitty launcher overrides preventing terminal tab-key interception.

- Observational CLI hooks for working/permission/input/ready/error statuses,
  unread markers and opt-in generic desktop/sound notifications.
- Global fuzzy switcher, previous-chat navigation, command palette, shortcut
  popup and collapse-all-projects action, including Cyrillic equivalents.
- Cancellable bounded message/Markdown search, note catalog and adding mouse
  selections to notes without discarding existing Neovim buffers.
- Persistent panel proportions with mouse dragging, sidebar toggle and chat
  maximization.

- Initial public pre-1.0 source distribution (Cargo package version 0.1.0).
- Project groups, search, pins, live rename and multiple Claude CLI sessions.
- Directory picker, per-chat Markdown/Neovim notes and keyboard/mouse navigation.
- Chat-only mouse selection and clipboard copying; active-output viewing in Neovim.
- Ghostty/Kitty desktop installation and terminal palette support.
- Linux unit/PTY CI, CodeQL, Dependabot, and community/security documentation.

[Unreleased]: https://github.com/andrey-losikhin/claude-code-tui/commits/main

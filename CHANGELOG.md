# Changelog

Notable changes are recorded here using the [Keep a Changelog](https://keepachangelog.com/en/1.1.0/)
format. Versions follow [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]
- The application is now VertuhAI: the command is `vertuhai`, the repository is `andrey-losikhin/vertuhai`. The `claude-code-tui` command remains as a link; settings and notes stay where they were.

- English interface. The language follows the system locale; switch it from Alt+K or set `CCT_LANG`.

- The z-flow commands for Claude Code and Codex are included in `flow/` with an installer that keeps your own files.

- The desktop launcher is now named VertuhAI. Searching the menu for Claude still finds it.

- Group open chats by project and task when several projects are open, with a count of chats waiting for you (Alt+W goes to the next one).

- Use h/j/k/l instead of arrows in lists, Alt+Shift+H/J/K/L between panels and Ctrl+J/K where letters type text.

- Fixed new Codex 0.180 chats not joining their task: status, limits and handing a review back to Claude work again.

- Alt+Space, then R in a chat without a task offers to pick one.

- Ask before Alt+Q stops chats that are still working.

- Offer the chats open at the last exit or crash: Alt+O, first item.

- Show search matches with the neighbouring messages: → in the results, then ←/→ between matches.

- Name the agent and the project in desktop notifications.

- Bring back a hidden project with U right after hiding it, or any of them from Alt+K.

- Keep settings changed in another window instead of overwriting them.

- Include a short stage, gate, artifact and next-action summary when handing a shared flow state to Codex.

- Open the window at once and load the chat history in the background.

- Read the history once at startup instead of twice, and do not open unchanged files later.

- Keep a task folder selected when a new chat appears in it.

- Close a chat without freezing the interface while its CLI stops.

- Fixed message search losing results: one very long record no longer hides the rest of a chat, a chat with many hits no longer crowds out the others, and chats over 32 MiB are searched. Search now uses several threads.

- Continue a task with your own message, such as an approval or an external review, with Alt+Space, then Shift+D or Shift+X.

- Review a task in Codex and hand the finished review back to Claude with Alt+Space, then R.

- Pick the agent for a new chat with D (Claude) or X (Codex) in a small window without the solid orange background.

- Draw the Claude and Codex icons two cells wide in Kitty.

- Copy wrapped chat text as whole paragraphs whatever character a row starts with, and drop quote bars from replies that open with a quote and from nested quotes.

- Keep the interface responsive while copying: the clipboard program runs in the background and queued mouse motion no longer redraws every step.

- Use a terminal icon with a translucent ASCII eye in the desktop launcher.

- Mark limits with the Claude and Codex icons instead of names when the icon font is active, and light at least one bar cell for any use.

- Pass extra launcher arguments to the terminal, for example `claude-code-tui-launch --class my-window`.

- Separate Claude and Codex limits with dividers and agent colors, and state that both percentages show usage.

- Group all shortcuts by section in Alt+H, use two columns in wide windows, and show the focused panel's keys in the footer.

- Switch between open chats from any panel with Alt+PageUp/PageDown.

- Ask for confirmation when Alt+X would close a chat that is still working.

- Jump to the next chat waiting for a reply or permission with Alt+W.

- Show limits from 90% in red and the time left until each reset.

- Search shortcuts by typing in Alt+H.

- Move the notification toggles to the command palette. Alt+T and Alt+A now reach the CLI.

- Q in the project list no longer exits; use Alt+Q.

- Fixed history updates stopping after a Codex command with a non-breaking space before a state file name.

- Fixed Alt+6 (new Codex chat) and Alt+letter shortcuts being taken by Kitty tab bindings in the application window.

- Show five-hour and weekly limits for both Claude and Codex without an open chat, and keep the last known Claude values across restarts.

- Offer the other agent, manually or through the armed transfer, when the current one has used 90% of its five-hour limit.

- Color the focused panel border by agent regardless of Alt+Y, and show the task stage and latest context size in task headers.

- Bind a chat to a task by hand with Alt+Space → B. The binding survives restarts.

- Ask which state file to continue from when a task has two, instead of blocking the launch.

- Read only the appended part of growing chat histories.

- Read messages and subagents from Codex 0.177+ history, restoring flow groups, search and handoff detection. Group flow chats when text follows an existing task name or the task state was written from the shell. Claude and Codex labels now have distinct colors.

- Fixed Kitty startup with the agent icon font installed.

- Show Claude and Codex logos in Kitty with agent names as a fallback.

- Fixed flow menu shortcuts with Alt held, including Claude and Codex continuation.

- Prefer Kitty when both supported terminals are installed.

- Fixed Codex launch from desktop sessions missing the user npm prefix. Show indexed Codex thread names, user prompt previews and a distinct `>_` marker.

- Separated dated Codex scratch folders from regular projects and added spacing after chat icons. Claude chats now use ✦.

- Added optional Codex chats, shared task navigation, history search, usage indicators and agent-specific accents. Claude remains the default.

### Added

- Added the VertuhAI logo to the README and desktop launcher.

- Browse live chat previews and close individual sessions from Alt+Space → T with English and Russian Vim keys.

- Ctrl-click visible project file paths in chat to edit them at the indicated line in your configured Neovim.

- Group z-flow chats in the sidebar with chat counts and tree branches. Alt+Space opens a contextual menu with English and Russian bindings for task navigation, continuation, automatic handoff, filtering and copying.

- Copy words and paragraphs with repeated clicks, or use the chat border to copy quotes and code. Shift-drag preserves formatting. Copied selections flash for 500 ms.

### Fixed

- Recover z-flow groups from unambiguous handoffs and project state edits when the command lacks a task name.

- Keep reading streamed responses after interrupted PTY reads.
- Resume suspended PTY sessions on keyboard input and reject overflowing pastes before sending any part of them.

- Respect persistent usage panel opt-in and join quoted prose across padded line breaks.

- Strip decorative quote bars from mouse selections while preserving table borders.

- Join terminal wraps and likely word-wrapped prose when copying chat selections.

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

[Unreleased]: https://github.com/andrey-losikhin/vertuhai/commits/main

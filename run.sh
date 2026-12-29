#!/usr/bin/env bash
set -euo pipefail
project_root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
source "$project_root/scripts/cargo-build.sh"
terminal_kind=auto
if [[ $# -gt 0 ]]; then
    if [[ $# -eq 2 && $1 == --terminal ]]; then
        terminal_kind=$2
    elif [[ $# -eq 1 && ($1 == --help || $1 == -h) ]]; then
        say 'Использование: ./run.sh [--terminal ghostty|kitty|here]' 'Usage: ./run.sh [--terminal ghostty|kitty|here]'
        say 'Отдельное окно TUI; here - запуск в текущем терминале.' 'Opens a separate window; here runs in the current terminal.'
        exit 0
    else
        say 'Использование: ./run.sh [--terminal ghostty|kitty|here]' 'Usage: ./run.sh [--terminal ghostty|kitty|here]' >&2
        exit 2
    fi
fi
if [[ $terminal_kind == auto ]]; then
    if command -v kitty >/dev/null; then
        terminal_kind=kitty
    elif command -v ghostty >/dev/null; then
        terminal_kind=ghostty
    else
        terminal_kind=here
    fi
fi
case $terminal_kind in
    ghostty|kitty) command -v "$terminal_kind" >/dev/null || { say "Не найден $terminal_kind" "$terminal_kind not found" >&2; exit 1; } ;;
    here) ;;
    *) say "Неизвестный терминал: $terminal_kind" "Unknown terminal: $terminal_kind" >&2; exit 2 ;;
esac
tui_cargo_build build --manifest-path "$project_root/Cargo.toml" --target-dir "$project_root/target" --locked
binary="$project_root/target/debug/vertuhai"
terminal_args=()
if [[ $terminal_kind == kitty ]] && [[ $(fc-match -f '%{family}' 'CCT Agents' 2>/dev/null || true) == 'CCT Agents' ]]; then
    terminal_args+=(-o 'symbol_map U+F5000-U+F5001 CCT Agents' -o 'env CCT_AGENT_ICONS=1')
fi
for panel_digit in 1 2 3 4 6; do
    case $terminal_kind in
        ghostty) terminal_args+=("--keybind=alt+digit_${panel_digit}=esc:${panel_digit}" "--keybind=alt+${panel_digit}=esc:${panel_digit}") ;;
        kitty) terminal_args+=(-o "map alt+${panel_digit} send_text all \x1b${panel_digit}") ;;
    esac
done
# User Kitty bindings would otherwise take these keys; an empty action passes them to the TUI.
# Alt+V is left alone: it commonly opens the scrollback plugin.
if [[ $terminal_kind == kitty ]]; then
    kitty_fallback=
    # Older Kitty lacks the option that covers non-Latin layouts.
    if kitty +runpy 'from kitty.options.utils import KeyFallbackType' >/dev/null 2>&1; then
        kitty_fallback='--allow-fallback=shifted,ascii '
    fi
    for command_key in a b c d e f g h i j k l m n o p q s t u w x y z; do
        terminal_args+=(-o "map ${kitty_fallback}alt+${command_key}")
    done
fi
case $terminal_kind in
    ghostty)
        exec ghostty "${terminal_args[@]}" --working-directory="$project_root" -e "$binary"
        ;;
    kitty)
        exec kitty "${terminal_args[@]}" --directory="$project_root" "$binary"
        ;;
    here) exec "$binary" ;;
esac

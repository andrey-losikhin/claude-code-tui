#!/usr/bin/env bash
set -euo pipefail
project_root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
source "$project_root/scripts/cargo-build.sh"
terminal_kind=auto
build=true
while [[ $# -gt 0 ]]; do
    case $1 in
        --terminal) [[ $# -ge 2 ]] || { say 'Укажите ghostty или kitty' 'Specify ghostty or kitty' >&2; exit 2; }; terminal_kind=$2; shift 2 ;;
        --no-build) build=false; shift ;;
        -h|--help) say 'Использование: ./install.sh [--terminal ghostty|kitty] [--no-build]' 'Usage: ./install.sh [--terminal ghostty|kitty] [--no-build]'; exit 0 ;;
        *) say "Неизвестный аргумент: $1" "Unknown argument: $1" >&2; exit 2 ;;
    esac
done
if [[ $terminal_kind == auto ]]; then
    if command -v kitty >/dev/null; then terminal_kind=kitty
    elif command -v ghostty >/dev/null; then terminal_kind=ghostty
    else say 'Для запуска нужен Ghostty или Kitty' 'Ghostty or Kitty is required' >&2; exit 1
    fi
fi
case $terminal_kind in
    ghostty|kitty) command -v "$terminal_kind" >/dev/null || { say "Не найден $terminal_kind" "$terminal_kind not found" >&2; exit 1; } ;;
    *) say "Неизвестный терминал: $terminal_kind" "Unknown terminal: $terminal_kind" >&2; exit 2 ;;
esac
command -v python3 >/dev/null || { say 'Для установки нужен python3' 'python3 is required for the installation' >&2; exit 1; }
if [[ $build == true ]]; then
    tui_cargo_build build --release --manifest-path "$project_root/Cargo.toml" --target-dir "$project_root/target" --locked
fi
binary="$project_root/target/release/vertuhai"
[[ -x $binary ]] || { say 'Нет release-сборки; запустите без --no-build' 'No release build; run without --no-build' >&2; exit 1; }
: "${HOME:?HOME is not set}"
bin_dir="$HOME/.local/bin"
applications_dir="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
[[ $HOME == /* && $applications_dir == /* ]] || { say 'HOME/XDG_DATA_HOME должны быть абсолютными путями' 'HOME/XDG_DATA_HOME must be absolute paths' >&2; exit 1; }
install -d "$bin_dir" "$applications_dir"
install -Dm644 "$project_root/assets/vertuhai-icon.svg" "${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/scalable/apps/vertuhai.svg"
font_dir="${XDG_DATA_HOME:-$HOME/.local/share}/fonts/vertuhai"
install -Dm644 "$project_root/assets/cct-agents.ttf" "$font_dir/cct-agents.ttf"
install -Dm644 "$project_root/assets/cct-agents.LICENSE" "$font_dir/cct-agents.LICENSE"
install -m 755 "$binary" "$bin_dir/vertuhai"
launcher="$bin_dir/vertuhai-launch"
{
    printf '#!/usr/bin/env bash\nset -euo pipefail\nterminal_kind=%q\n' "$terminal_kind"
    cat <<'LAUNCH'
# Extra arguments go to the terminal, for example: --class my-window
bin_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
export PATH="$bin_dir:/usr/local/bin:$PATH"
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
    ghostty) exec ghostty "${terminal_args[@]}" --working-directory="$HOME" "$@" -e "$bin_dir/vertuhai" ;;
    kitty) exec kitty "${terminal_args[@]}" --directory="$HOME" "$@" "$bin_dir/vertuhai" ;;
esac
LAUNCH
} > "$launcher"
chmod 755 "$launcher"
# The former name keeps working as a command; its menu entry, icon and font are replaced.
data_dir="${XDG_DATA_HOME:-$HOME/.local/share}"
ln -sfn vertuhai "$bin_dir/claude-code-tui"
ln -sfn vertuhai-launch "$bin_dir/claude-code-tui-launch"
rm -f -- "$applications_dir/claude-code-tui.desktop" \
    "$data_dir/icons/hicolor/scalable/apps/claude-code-tui.svg" \
    "$data_dir/fonts/claude-code-tui/cct-agents.ttf" \
    "$data_dir/fonts/claude-code-tui/cct-agents.LICENSE"
rmdir -- "$data_dir/fonts/claude-code-tui" 2>/dev/null || true
python3 - "$launcher" "$applications_dir/vertuhai.desktop" <<'PY'
from pathlib import Path
import sys
launcher, desktop = sys.argv[1:]
# Exec quoting is applied before desktop string escaping.
quoted = '"' + ''.join('\\' + c if c in '\\"`$' else c for c in launcher) + '"'
quoted = quoted.replace('\\', '\\\\').replace('%', '%%').replace('\n', '\\n').replace('\r', '\\r')
Path(desktop).write_text('[Desktop Entry]\n'
    'Type=Application\nName=VertuhAI\n'
    'Comment=Claude Code chats and Markdown notes\n'
    'Comment[ru]=Чаты Claude Code и Markdown-заметки\n'
    f'Exec={quoted}\nIcon=vertuhai\n'
    'Terminal=false\nCategories=Development;\n'
    'Keywords=Claude;AI;TUI;Notes;\n', encoding='utf-8')
Path(desktop).chmod(0o644)
PY
if command -v desktop-file-validate >/dev/null; then
    desktop-file-validate "$applications_dir/vertuhai.desktop"
fi
if command -v update-desktop-database >/dev/null; then
    update-desktop-database "$applications_dir"
fi
say "Установлено: VertuhAI. Команда: vertuhai" "Installed: VertuhAI. Command: vertuhai"
say "Ярлык: $applications_dir/vertuhai.desktop" "Menu entry: $applications_dir/vertuhai.desktop"

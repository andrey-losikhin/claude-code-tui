#!/usr/bin/env bash
# Copies the task flow into ~/.claude and ~/.codex. Settings are never changed.
set -euo pipefail
flow_root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
force=false dry_run=false codex=auto
usage='Usage: flow/install.sh [--dry-run] [--force] [--codex|--no-codex]'
for argument in "$@"; do
    case $argument in
        --dry-run) dry_run=true ;;
        --force) force=true ;;
        --codex) codex=true ;;
        --no-codex) codex=false ;;
        -h|--help) echo "$usage"; exit 0 ;;
        *) echo "$usage" >&2; exit 2 ;;
    esac
done
: "${HOME:?HOME is not set}"
if [[ $codex == auto ]]; then
    codex=false
    if [[ -d $HOME/.codex ]]; then codex=true; fi
fi
# Checksums of what was installed, to tell an update from a file edited by the user.
manifest="$HOME/.claude/.vertuhai-flow.sha256"

checksum() { sha256sum < "$1" | cut -d ' ' -f 1; }

sources=() targets=()
collect() {
    local file
    while IFS= read -r -d '' file; do
        sources+=("$1/$file")
        targets+=("$2/$file")
    done < <(cd "$1" && find . -type f -not -path '*/__pycache__/*' -printf '%P\0' | sort -z)
}
collect "$flow_root/claude" "$HOME/.claude"
if [[ $codex == true ]]; then collect "$flow_root/codex" "$HOME/.codex"; fi

new=0 updated=0 same=0 conflicts=()
changes=()
for index in "${!sources[@]}"; do
    target=${targets[index]}
    if [[ ! -e $target && ! -L $target ]]; then
        new=$((new + 1))
    elif cmp -s "${sources[index]}" "$target"; then
        same=$((same + 1))
        continue
    elif [[ -f $target && -f $manifest ]] && grep -qxF "$(checksum "$target")  $target" "$manifest"; then
        updated=$((updated + 1))
    else
        conflicts+=("$target")
    fi
    changes+=("$index")
done
echo "New: $new, updated: $updated, unchanged: $same, different: ${#conflicts[@]}"
if [[ ${#conflicts[@]} -gt 0 ]]; then
    printf '  %s\n' "${conflicts[@]}"
    if [[ $force == false ]]; then
        echo 'These files are yours or were edited; nothing was installed. --force backs them up and replaces them.' >&2
        exit 1
    fi
fi
if [[ $dry_run == true ]]; then echo 'Dry run: nothing was changed.'; exit 0; fi

if [[ ${#conflicts[@]} -gt 0 ]]; then
    backup="$HOME/.claude/backups/vertuhai-flow-$(date +%Y%m%d-%H%M%S)"
    for target in "${conflicts[@]}"; do
        mkdir -p "$backup/$(dirname "${target#"$HOME"/}")"
        cp -a "$target" "$backup/${target#"$HOME"/}"
    done
    echo "Backup: $backup"
fi
for index in "${changes[@]}"; do
    # A symlinked file is replaced, not written through.
    install -D -m 644 "${sources[index]}" "${targets[index]}"
done
mkdir -p "$HOME/.claude"
for index in "${!sources[@]}"; do
    printf '%s  %s\n' "$(checksum "${targets[index]}")" "${targets[index]}"
done > "$manifest"
echo 'Installed. Restart Claude Code and run /z-flow.'

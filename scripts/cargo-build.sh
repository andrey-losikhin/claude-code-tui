#!/usr/bin/env bash
# Shared by the launchers.
# Prints the Russian text for a Russian locale and the English one otherwise.
say() {
    case ${LC_ALL:-${LC_MESSAGES:-${LANG:-}}} in
        ru*) printf '%s\n' "$1" ;;
        *) printf '%s\n' "$2" ;;
    esac
}
# Fall back only when the selected compiler cannot start.
tui_cargo_build() {
    local compiler_error rustup_binary fallback_compiler
    if compiler_error=$("${RUSTC:-rustc}" -vV 2>&1); then
        cargo "$@"
        return
    fi
    if [[ -z ${RUSTC:-} ]]; then
        rustup_binary=$(command -v rustup || true)
        if [[ -z $rustup_binary && -x ${CARGO_HOME:-${HOME:-}/.cargo}/bin/rustup ]]; then
            rustup_binary="${CARGO_HOME:-${HOME:-}/.cargo}/bin/rustup"
        fi
        if [[ -n $rustup_binary ]] &&
            fallback_compiler=$("$rustup_binary" which --toolchain stable rustc 2>/dev/null) &&
            "$fallback_compiler" -vV >/dev/null 2>&1; then
            say 'Системный rustc недоступен; сборка через rustup stable.' 'The system rustc does not work; building with rustup stable.' >&2
            RUSTC="$fallback_compiler" "$rustup_binary" run stable cargo "$@"
            return
        fi
    fi
    say 'Не удалось запустить компилятор Rust:' 'Could not start the Rust compiler:' >&2
    printf '%s\n' "$compiler_error" >&2
    say 'Установите исправный Rust через rustup: https://rustup.rs' 'Install a working Rust with rustup: https://rustup.rs' >&2
    say 'Если RUSTC задан вручную, проверьте указанный компилятор.' 'If RUSTC is set by hand, check that compiler.' >&2
    return 1
}

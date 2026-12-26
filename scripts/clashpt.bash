# Source this file from .bashrc to apply ClashPT proxy settings in the current shell.
_clashpt_project_dir=$(CDPATH= cd -P -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd -P) || return
_clashpt_release_binary="$_clashpt_project_dir/target/release/clashpt"
unset _clashpt_project_dir

_clashpt_exec() {
    if type -P clashpt >/dev/null; then
        command clashpt "$@"
    elif [[ -x "$_clashpt_release_binary" ]]; then
        "$_clashpt_release_binary" "$@"
    else
        printf '%s\n' 'clashpt: executable not found in PATH or target/release' >&2
        return 127
    fi
}

_clashpt_set_proxy() {
    local shell_code
    shell_code=$(_clashpt_exec "$@" --shell) || return
    builtin eval "$shell_code"
}

_clashpt_apply_proxy() {
    _clashpt_set_proxy "$@" || return
    _clashpt_exec "$@" --applied
}

_clashpt_proxy_matches() (
    [[ -n "$1" ]] || return 1
    # Evaluate in a subshell to leave the current shell's proxy settings untouched.
    local -a previous=("${HTTP_PROXY-}" "${HTTPS_PROXY-}" "${ALL_PROXY-}"
        "${http_proxy-}" "${https_proxy-}" "${all_proxy-}")
    builtin eval "$1" || return
    [[ "${HTTP_PROXY-}" == "${previous[0]}" && "${HTTPS_PROXY-}" == "${previous[1]}"
        && "${ALL_PROXY-}" == "${previous[2]}" && "${http_proxy-}" == "${previous[3]}"
        && "${https_proxy-}" == "${previous[4]}" && "${all_proxy-}" == "${previous[5]}" ]]
)

_clashpt_sync_proxy() {
    local profile="$1" state
    shift
    if state=$(_clashpt_exec "$@" status "$profile" --json 2>/dev/null) && [[ "$state" == *'"running":true'* ]]; then
        _clashpt_set_proxy "$@" proxy on "$profile"
    else
        _clashpt_set_proxy "$@" proxy off
    fi
}

clashpt() {
    local -a args=("$@") options=()
    local subcommand='' action='' previous='' tracked='' system='' index

    for (( index = 0; index < ${#args[@]}; index++ )); do
        case "${args[index]}" in
            --data-dir|--mihomo)
                options+=("${args[index]}")
                index=$((index + 1))
                if (( index < ${#args[@]} )); then
                    options+=("${args[index]}")
                fi
                ;;
            --system) system=yes; options+=(--system) ;;
            --all) action=all ;;
            --data-dir=*|--mihomo=*) options+=("${args[index]}") ;;
            --config) index=$((index + 1)) ;;
            -h|--help|-V|--version|--shell|--applied)
                _clashpt_exec "${args[@]}"
                return
                ;;
            --) break ;;
            --*) ;;
            *)
                if [[ -z "$subcommand" ]]; then
                    subcommand="${args[index]}"
                elif [[ -z "$action" ]]; then
                    action="${args[index]}"
                fi
                ;;
        esac
    done

    case "$subcommand" in
        start)
            _clashpt_exec "${args[@]}" || return
            if [[ -z "$action" ]]; then
                _clashpt_set_proxy "${options[@]}" proxy on
            fi
            ;;
        proxy)
            if [[ "$action" == on || "$action" == off ]]; then
                _clashpt_apply_proxy "${args[@]}"
            else
                _clashpt_exec "${args[@]}"
            fi
            ;;
        stop|tui|profile)
            if [[ -n "$system" ]]; then
                _clashpt_exec "${args[@]}" || return
                if [[ "$subcommand" == stop ]]; then
                    _clashpt_set_proxy "${options[@]}" proxy off
                fi
                return 0
            fi
            tracked=${CLASHPT_PROXY_PROFILE-}
            if [[ -n "$tracked" ]]; then
                previous=$(_clashpt_exec "${options[@]}" proxy on "$tracked" --shell 2>/dev/null) || previous=''
                if ! _clashpt_proxy_matches "$previous"; then
                    tracked=''
                fi
            fi
            _clashpt_exec "${args[@]}" || return
            if [[ -n "$tracked" ]]; then
                _clashpt_sync_proxy "$tracked" "${options[@]}"
            fi
            ;;
        *) _clashpt_exec "${args[@]}" ;;
    esac
}

clash() {
    clashpt "$@"
}

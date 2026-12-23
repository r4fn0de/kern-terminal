

# Typing a bare coding agent opens Kern's native chat instead of its TUI; extra
# arguments still run the real program. The app sets KERN_AGENTS_AS_CHAT from Settings.
if [[ ${KERN_AGENTS_AS_CHAT:-0} == 1 && -n ${KERN_EXE:-} ]]; then
    __kern_agent() {
        local name=$1
        shift
        if (( $# > 0 )); then
            command "$name" "$@"
        else
            "$KERN_EXE" acp "$name"
        fi
    }
    codex() { __kern_agent codex "$@"; }
    claude() { __kern_agent claude "$@"; }
    omp() { __kern_agent omp "$@"; }
    pi() { __kern_agent pi "$@"; }
fi

# Kern shell integration bootstrap. Bash executes this once as the inherited PROMPT_COMMAND.
_kern_inherited_prompt=${KERN_ORIG_PROMPT_COMMAND-}
unset KERN_ORIG_PROMPT_COMMAND
export -n PROMPT_COMMAND 2>/dev/null

_kern_running=0
_kern_at_prompt=0

_kern_urlencode() {
    local input=$1 out= byte hex_digits=0123456789ABCDEF
    local LC_ALL=C
    local i n hi lo
    for (( i = 0; i < ${#input}; i++ )); do
        byte=${input:i:1}
        case $byte in
            [a-zA-Z0-9._~/-])
                out+=$byte
                ;;
            *)
                builtin printf -v n '%d' "'$byte"
                if (( n < 0 )); then
                    (( n += 256 ))
                fi
                hi=$(( n >> 4 ))
                lo=$(( n & 15 ))
                out+="%${hex_digits:hi:1}${hex_digits:lo:1}"
                ;;
        esac
    done
    KERN_URLENCODED=$out
}

_kern_preexec() {
    local rc=$?
    local LC_ALL=C
    if [[ $BASH_COMMAND == _kern_precmd ]]; then
        return "$rc"
    fi
    if (( _kern_at_prompt && ! _kern_running )); then
        _kern_running=1
        _kern_at_prompt=0
        if (( ${#BASH_COMMAND} <= 2048 )); then
            _kern_urlencode "$BASH_COMMAND"
            builtin printf '\033]133;C;cmdline_url=%s\007' "$KERN_URLENCODED"
        else
            builtin printf '\033]133;C\007'
        fi
    fi
    return "$rc"
}

_kern_precmd() {
    local rc=$?
    if (( _kern_running )); then
        builtin printf '\033]133;D;%d\007' "$rc"
    fi
    _kern_running=0
    _kern_urlencode "$PWD"
    builtin printf '\033]7;file://%s\007\033]133;A\007' "$KERN_URLENCODED"
    _kern_prompt_rc=$rc
    return "$rc"
}

_kern_ready() {
    local rc=${_kern_prompt_rc:-0}
    _kern_at_prompt=1
    return "$rc"
}

if [[ -z $(builtin trap -p DEBUG) ]]; then
    builtin trap '_kern_preexec' DEBUG
fi

PROMPT_COMMAND='_kern_precmd'
if [[ -n $_kern_inherited_prompt ]]; then
    PROMPT_COMMAND+=$'\n'
    PROMPT_COMMAND+=$_kern_inherited_prompt
fi
PROMPT_COMMAND+=$'\n_kern_ready'
unset _kern_inherited_prompt

_kern_precmd
_kern_at_prompt=1

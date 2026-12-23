# Kern shell integration: finish ZDOTDIR restoration, chain the real login file, then install hooks.
if [[ ${KERN_ZDOTDIR_SET:-0} == 1 ]]; then
    ZDOTDIR=$KERN_ZDOTDIR
else
    unset ZDOTDIR
fi
unset KERN_ORIG_ZDOTDIR KERN_ZDOTDIR KERN_ZDOTDIR_SET
if [[ -r ${ZDOTDIR-$HOME}/.zlogin ]]; then
    source "${ZDOTDIR-$HOME}/.zlogin"
fi

if [[ -o interactive ]]; then
    typeset -g _kern_running=0

    function _kern_urlencode() {
        local input=$1 out= byte hex
        local LC_ALL=C
        local i
        local -i16 code
        for (( i = 1; i <= ${#input}; i++ )); do
            byte=${input[i]}
            case $byte in
                [a-zA-Z0-9._~/-])
                    out+=$byte
                    ;;
                *)
                    (( code = #byte ))
                    hex=${(U)${code#16#}}
                    if (( ${#hex} == 1 )); then
                        hex=0$hex
                    fi
                    out+="%$hex"
                    ;;
            esac
        done
        REPLY=$out
    }

    function _kern_preexec() {
        local LC_ALL=C
        local REPLY
        _kern_running=1
        if (( ${#1} <= 2048 )); then
            _kern_urlencode "$1"
            builtin printf '\033]133;C;cmdline_url=%s\007' "$REPLY"
        else
            builtin printf '\033]133;C\007'
        fi
    }

    function _kern_precmd() {
        local rc=$?
        local REPLY
        if (( ${_kern_running:-0} )); then
            builtin printf '\033]133;D;%d\007' "$rc"
        fi
        _kern_running=0
        _kern_urlencode "$PWD"
        builtin printf '\033]7;file://%s\007\033]133;A\007' "$REPLY"
        return "$rc"
    }

    autoload -Uz add-zsh-hook
    add-zsh-hook preexec _kern_preexec
    add-zsh-hook precmd _kern_precmd
    preexec_functions=( _kern_preexec ${preexec_functions:#_kern_preexec} )
    precmd_functions=( _kern_precmd ${precmd_functions:#_kern_precmd} )
fi

# Kern shell integration: chain the real user startup file, then resume in the shim directory.
if [[ ${KERN_ZDOTDIR_SET:-0} == 1 ]]; then
    ZDOTDIR=$KERN_ZDOTDIR
else
    unset ZDOTDIR
fi
if [[ -r ${ZDOTDIR-$HOME}/.zshrc ]]; then
    source "${ZDOTDIR-$HOME}/.zshrc"
fi
if [[ -n ${ZDOTDIR+x} ]]; then
    typeset -g KERN_ZDOTDIR=$ZDOTDIR
    typeset -g KERN_ZDOTDIR_SET=1
else
    typeset -g KERN_ZDOTDIR_SET=0
fi
ZDOTDIR=__KERN_ZDOTDIR__

# Typing a bare coding agent opens Kern's native chat instead of its TUI; extra
# arguments still run the real program. The app sets KERN_AGENTS_AS_CHAT from Settings.
if [[ ${KERN_AGENTS_AS_CHAT:-0} == 1 && -n ${KERN_EXE:-} ]]; then
    __kern_agent() {
        if (( $# > 1 )); then
            command "$1" "${@:2}"
        else
            "$KERN_EXE" acp "$1"
        fi
    }
    codex() { __kern_agent codex "$@"; }
    claude() { __kern_agent claude "$@"; }
    omp() { __kern_agent omp "$@"; }
    pi() { __kern_agent pi "$@"; }
fi

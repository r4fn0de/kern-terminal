# Kern shell integration: chain the real user startup file, then resume in the shim directory.
if [[ ${KERN_ZDOTDIR_SET:-0} == 1 ]]; then
    ZDOTDIR=$KERN_ZDOTDIR
else
    unset ZDOTDIR
fi
if [[ -r ${ZDOTDIR-$HOME}/.zprofile ]]; then
    source "${ZDOTDIR-$HOME}/.zprofile"
fi
if [[ -n ${ZDOTDIR+x} ]]; then
    typeset -g KERN_ZDOTDIR=$ZDOTDIR
    typeset -g KERN_ZDOTDIR_SET=1
else
    typeset -g KERN_ZDOTDIR_SET=0
fi
ZDOTDIR=__KERN_ZDOTDIR__

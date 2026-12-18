# Kern shell integration: chain the real user startup file, then resume in the shim directory.
if [[ -n ${KERN_ORIG_ZDOTDIR+x} ]]; then
    ZDOTDIR=$KERN_ORIG_ZDOTDIR
else
    unset ZDOTDIR
fi
if [[ -r ${ZDOTDIR-$HOME}/.zshenv ]]; then
    source "${ZDOTDIR-$HOME}/.zshenv"
fi
if [[ -n ${ZDOTDIR+x} ]]; then
    typeset -g KERN_ZDOTDIR=$ZDOTDIR
    typeset -g KERN_ZDOTDIR_SET=1
else
    typeset -g KERN_ZDOTDIR_SET=0
fi
ZDOTDIR=__KERN_ZDOTDIR__

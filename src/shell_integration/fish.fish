# Kern shell integration for interactive Fish sessions.
function _kern_urlencode
    set -l encoded (string escape --style=url -- $argv[1] | string replace -a '%2F' '/')
    printf '%s' "$encoded"
end

function _kern_preexec --on-event fish_preexec
    set -g _kern_running 1
    set -l cmd $argv[1]
    set -l byte_count (string escape --style=url -- "$cmd" | string replace -ra '%[0-9A-Fa-f]{2}' x | string length)
    if test -n "$byte_count"; and test "$byte_count" -le 2048
        printf '\033]133;C;cmdline_url=%s\007' (_kern_urlencode "$cmd")
    else
        printf '\033]133;C\007'
    end
end

function _kern_postexec --on-event fish_postexec
    set -l rc $status
    if test "$_kern_running" = 1
        printf '\033]133;D;%d\007' "$rc"
    end
    set -g _kern_running 0
end

function _kern_prompt --on-event fish_prompt
    printf '\033]7;file://%s\007\033]133;A\007' (_kern_urlencode "$PWD")
end

set -g _kern_running 0

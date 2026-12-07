# fish emits fish_prompt before evaluating the prompt function. Wrap that
# function once so every registered event handler has finished before dispatch.
functions --copy fish_prompt __jam_user_prompt
function fish_prompt
    functions --erase fish_prompt
    functions --copy __jam_user_prompt fish_prompt
    functions --erase __jam_user_prompt
    set -l dir $JAM_SHELL_HANDOFF
    set -l cli $JAM_SHELL_HELPER
    set -l returns $JAM_SHELL_RETURN
    set -e JAM_SHELL_HANDOFF JAM_SHELL_HELPER JAM_SHELL_RETURN
    if test "$returns" = 0
        exec "$cli" __foreground "$dir" </dev/tty >/dev/tty 2>/dev/tty
    end
    "$cli" __foreground "$dir" </dev/tty >/dev/tty 2>/dev/tty
    or exit $status
    fish_prompt
end

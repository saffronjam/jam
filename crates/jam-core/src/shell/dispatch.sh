# Running at the first prompt gives the job normal foreground terminal control.
# All arguments and paths are data. The shell only invokes the installed helper.
__jam_dir=$JAM_SHELL_HANDOFF
__jam_cli=$JAM_SHELL_HELPER
__jam_return=$JAM_SHELL_RETURN
unset JAM_SHELL_HANDOFF JAM_SHELL_HELPER JAM_SHELL_RETURN
if [ "$__jam_return" = 0 ]; then
    exec "$__jam_cli" __foreground "$__jam_dir"
fi
"$__jam_cli" __foreground "$__jam_dir" || exit $?
unset __jam_dir __jam_cli __jam_return

if [ "${JAM_PREVIOUS_ENV+x}" ]; then
    export ENV="$JAM_PREVIOUS_ENV"
    unset JAM_PREVIOUS_ENV
    if [ -r "$ENV" ]; then . "$ENV"; fi
else
    unset ENV
fi
# Bash in sh mode also supports PROMPT_COMMAND; let its hooks run first.
if [ -n "${BASH_VERSION-}" ]; then
    __jam_prev_prompt=${PROMPT_COMMAND-}
    PROMPT_COMMAND="${PROMPT_COMMAND-}
PROMPT_COMMAND=\$__jam_prev_prompt; unset __jam_prev_prompt; . \"\$JAM_SHELL_HANDOFF/dispatch\""
else
    . "$JAM_SHELL_HANDOFF/dispatch"
fi

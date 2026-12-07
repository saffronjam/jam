# The first prompt runs this file at top level. Login mode is real, but Jam
# defers the profile reads so it can append its handoff after the user's hooks.
unset PROMPT_COMMAND
if [[ ${JAM_PREVIOUS_PROMPT+x} ]]; then
    export PROMPT_COMMAND="$JAM_PREVIOUS_PROMPT"
    unset JAM_PREVIOUS_PROMPT
fi
[[ ! -r /etc/profile ]] || source /etc/profile
for __jam_profile in ~/.bash_profile ~/.bash_login ~/.profile; do
    if [[ -r "$__jam_profile" ]]; then
        source "$__jam_profile"
        break
    fi
done
unset __jam_profile
# Bash has entered PROMPT_COMMAND already. Run the just-loaded user hooks once
# for this first prompt. Later prompts are dispatched by Bash itself.
for __jam_hook in "${PROMPT_COMMAND[@]}"; do
    eval "$__jam_hook"
done
unset __jam_hook
. "$JAM_SHELL_HANDOFF/dispatch"

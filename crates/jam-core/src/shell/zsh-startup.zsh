# Source each real startup file with the user's ZDOTDIR in effect. Preserve
# changes it makes to ZDOTDIR for the next startup file and for child shells.
if [[ -n ${JAM_ZDOTDIR_SET-} ]]; then
    export ZDOTDIR="$JAM_ZDOTDIR"
else
    unset ZDOTDIR
fi
if [[ -r "${ZDOTDIR:-$HOME}/${__jam_rc}" ]]; then
    builtin source "${ZDOTDIR:-$HOME}/${__jam_rc}"
fi
if [[ $__jam_rc == .zlogin ]]; then
    unset JAM_ZDOTDIR JAM_ZDOTDIR_SET
    function __jam_first_prompt() {
        precmd_functions=( "${(@)precmd_functions:#__jam_first_prompt}" )
        unfunction __jam_first_prompt
        builtin source "$JAM_SHELL_HANDOFF/dispatch"
    }
    precmd_functions+=(__jam_first_prompt)
else
    export JAM_ZDOTDIR_SET="${ZDOTDIR+x}" JAM_ZDOTDIR="${ZDOTDIR-}"
    export ZDOTDIR="$JAM_SHELL_HANDOFF"
fi
unset __jam_rc

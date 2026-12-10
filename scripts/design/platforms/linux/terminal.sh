#!/bin/sh
# A private PTY gets one scene name from the driver. Never read shell startup files.
stty -echo
IFS= read -r scene
printf '\033[?25l\033[2J\033[H'
case "$scene" in
    shell) printf '❯ git status\nOn branch main\n\nNothing to commit, working tree clean.\n\n❯ ' ;;
    build) printf '❯ cargo build\n   Compiling jam-core\n   Compiling jam-render\n\n    Finished dev profile\n\nWatching for changes.\n' ;;
    tests) printf '❯ cargo test\n\nrunning 3 tests\n\ntest result: ok.\n' ;;
    native) printf 'Atlas / terminal reference\n\n  default   \033[1mbold\033[0m   \033[4munderlined\033[0m\n\n  Colors    \033[31mred\033[0m  \033[32mgreen\033[0m  \033[34mblue\033[0m\n  Coverage  \033[38;2;234;164;93m████████░░░░\033[0m  67%%\n  Unicode   ┌───┐   ░▒▓█   →\n            └───┘\n\n  Ready.\n' ;;
esac
exec cat >/dev/null

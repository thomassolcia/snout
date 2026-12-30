#!/bin/sh
# Checks the project on Linux: style, warnings and every test that does not need an administrator.
#   sh check.sh
# On Windows, check.ps1 calls it inside WSL with --no-style, because the style is the same there and here.
set -eu
here=$(cd "$(dirname "$0")" && pwd)

# Root can open everything, so the tests about what an account must not see have to run as someone else.
if [ "$(id -u)" = 0 ]; then
    person=$(getent passwd | awk -F: '$3 >= 1000 && $3 < 60000 { print $1; exit }')
    [ -n "$person" ] || { echo "The tests need an ordinary account, and this Linux only has root." >&2; exit 1; }
    home=$(getent passwd "$person" | cut -d: -f6)
    exec env HOME="$home" USER="$person" runuser -u "$person" -- bash -l "$here/check.sh" "$@"
fi
command -v cargo >/dev/null || { echo "Rust was not found in this Linux, for the account $(id -un)." >&2; exit 1; }

cd "$here"
case $here in
/mnt/[a-z]/*)
    # Compiling on a Windows drive takes many times longer, so the work happens on a copy in the Linux disk. The dates go along, and only what changed is compiled again.
    copy=${XDG_CACHE_HOME:-$HOME/.cache}/snout-check
    rm -rf "$copy/project"
    mkdir -p "$copy/project"
    git -c safe.directory='*' ls-files -z --cached --others --exclude-standard |
        rsync -a --ignore-missing-args --from0 --files-from=- ./ "$copy/project/"
    cd "$copy/project"
    export CARGO_TARGET_DIR="$copy/target"
    ;;
esac

logs=$(mktemp -d)
trap 'rm -rf "$logs"' EXIT
failed=0
# Says in one line what passed, and shows everything about what did not.
tell() {
    if [ "$2" = 0 ]; then
        echo "  $1: $(awk '/^test result/ { n += $4 } END { print n ? n " passed" : "ok" }' "$logs/$1")"
    else
        failed=1
        echo "  $1: FAILED"
        grep -vE '\.\.\. ok$|^ +Compiling ' "$logs/$1" | tail -n 150
    fi
}
step() {
    name=$1
    shift
    code=0
    "$@" >"$logs/$name" 2>&1 || code=$?
    tell "$name" "$code"
}

echo "Linux"
[ "${1:-}" = --no-style ] || step style cargo fmt --check
step warnings cargo clippy --locked --all-targets -- -D warnings
step build cargo test --locked --no-run
if [ "$failed" = 0 ]; then
    # The parts do not depend on each other, and together they take as long as the slowest one. The window runs once in each language.
    LC_ALL=C.UTF-8 cargo test --locked --no-fail-fast --lib >"$logs/engine" 2>&1 & engine=$!
    LC_ALL=C.UTF-8 cargo test --locked --no-fail-fast --test '*' >"$logs/programs" 2>&1 & programs=$!
    LC_ALL=C.UTF-8 cargo test --locked --no-fail-fast --bins >"$logs/window" 2>&1 & window=$!
    LC_ALL=pt_BR.UTF-8 cargo test --locked --bin snout >"$logs/window in Portuguese" 2>&1 & portuguese=$!
    code=0; wait $engine || code=$?; tell engine $code
    code=0; wait $programs || code=$?; tell programs $code
    code=0; wait $window || code=$?; tell window $code
    code=0; wait $portuguese || code=$?; tell "window in Portuguese" $code
fi
[ "$failed" = 0 ] || exit 1

# The push goes through without repeating all this when what passed is exactly what is in the commit.
if [ -z "${copy:-}" ] && tree=$(git rev-parse 'HEAD^{tree}' 2>/dev/null) && [ -z "$(git status --porcelain)" ]; then
    echo "$tree" >"$(git rev-parse --git-path snout-checked)"
fi

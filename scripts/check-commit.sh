#!/bin/bash
# All checks for one commit, including mutation tests for the lines it changes: scripts/check-commit.sh [commit] [--all]
# --all tests every line. The checks run in copies outside of this checkout, which stay there so that the next run is fast.
set -euo pipefail

# Set to 1 when the tests catch all mutants.
MUTANTS_BLOCK=0

commit=HEAD all=0
for argument in "$@"; do
    if [ "$argument" = --all ]; then all=1; else commit=$argument; fi
done
root=$(git -C "$(dirname "$0")" rev-parse --show-toplevel)
commit=$(git -C "$root" rev-parse --verify "$commit^{commit}")
work=${XDG_CACHE_HOME:-$HOME/.cache}/letter-maker-checks
mkdir -p "$work"
unset CARGO_TARGET_DIR

# Two pushes at the same time would overwrite each other's files. macOS has no flock.
if command -v flock >/dev/null; then
    exec 9>"$work/lock"
    flock 9
fi

checkout() {
    if [ ! -d "$1/.git" ]; then git clone --quiet --no-checkout "$root" "$1"; fi
    git -C "$1" fetch --quiet "$root" "$commit"
    git -C "$1" checkout --quiet --force --detach "$commit"
    # Failing property tests save their input, which would make the next run depend on the last one.
    git -C "$1" clean --quiet --force -d
}

echo "Checking ${commit:0:7}"
checkout "$work/1"
"$work/1/scripts/check.sh"
echo "Fast checks: ${SECONDS}s"

# Compare with the newest commit that already passed, or with main.
diff=$work/changes.diff
if [ $all = 1 ]; then
    changed=()
elif main=$(git -C "$root" merge-base "$commit" refs/remotes/origin/main 2>/dev/null); then
    touch "$work/passed"
    # Without -m1, because git would fail when grep stops reading early.
    base=$(git -C "$root" rev-list "$commit" "^$main" | grep -Fxf "$work/passed" | head -n 1 || true)
    base=${base:-$main}
    git -C "$root" diff --no-ext-diff --no-color --src-prefix=a/ --dst-prefix=b/ "$base" "$commit" >"$diff"
    changed=(--in-diff "$diff")
else
    echo "Mutation tests: skipped, there is no origin/main to compare with. Use --all to test every line."
    exit 0
fi
cd "$work/1"
list=$(cargo mutants --list ${changed[@]+"${changed[@]}"})
count=$(grep -c . <<<"$list" || true)
if [ "$count" = 0 ]; then
    echo "Mutation tests: no code changed"
    exit 0
fi

cores=$(getconf _NPROCESSORS_ONLN)
copies=$((cores / 4))
copies=$((copies > 8 ? 8 : copies < 1 ? 1 : copies))
copies=$((copies > count ? count : copies))
# A copy is only useful while its built dependencies are the same.
state=$(cat Cargo.toml Cargo.lock <(rustc -V) | git hash-object --stdin)
cargo test --quiet --no-run
for ((i = 2; i <= copies; i++)); do
    if [ "$(cat "$work/$i.state" 2>/dev/null)" != "$state" ]; then
        rm -rf "${work:?}/$i" "$work/$i.state"
        cp -Rp "$work/1" "$work/$i"
        echo "$state" >"$work/$i.state"
    fi
    checkout "$work/$i"
done

echo "Mutation tests: $count mutants in $copies copies"
pids=()
trap 'kill ${pids[@]+"${pids[@]}"} 2>/dev/null || true' EXIT
trap 'exit 1' INT TERM HUP
for ((i = 1; i <= copies; i++)); do
    (cd "$work/$i" && exec cargo mutants --in-place --shard "$((i - 1))/$copies" --sharding round-robin \
        --output "$work/$i/target" --colors never ${changed[@]+"${changed[@]}"} >"$work/$i.log" 2>&1) &
    pids+=($!)
done
result=0
for ((i = 1; i <= copies; i++)); do
    code=0
    wait "${pids[i - 1]}" || code=$?
    case $code in
    0) ;;
    # Mutants that no test caught, or that ran into the time limit
    2 | 3)
        result=1
        grep -E '^(MISSED|TIMEOUT)' "$work/$i.log" || cat "$work/$i.log"
        ;;
    *)
        cat "$work/$i.log" >&2
        echo "Mutation tests: cargo mutants stopped with code $code" >&2
        exit 1
        ;;
    esac
done
echo "All checks: ${SECONDS}s"
if [ $result = 0 ]; then
    echo "$commit" >>"$work/passed"
elif [ $MUTANTS_BLOCK = 1 ]; then
    echo "The tests did not notice the changes above. Add tests that do." >&2
    exit 1
else
    echo "The tests did not notice the changes above. This does not stop the push yet."
fi

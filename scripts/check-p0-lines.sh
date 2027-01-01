#!/usr/bin/env bash
set -euo pipefail

fail() {
    printf 'P0 Rust: %s\n' "$*" >&2
    exit 1
}

status=0
check_limit() {
    local label=$1 count=$2 limit=$3
    printf '%s: %d / %d lines\n' "$label" "$count" "$limit"
    if (( count > limit )); then
        printf '%s exceeds its %d-line limit.\n' "$label" "$limit" >&2
        status=1
    fi
}

declare -A grouped_files=()
grouped_total=0
check_group() {
    local label=$1 limit=$2 file lines count=0
    shift 2
    for file in "$@"; do
        [[ -z ${grouped_files[$file]-} ]] || fail "duplicate group assignment for $file"
        grouped_files[$file]=1
        [[ -f $file && ! -L $file ]] || fail "expected a regular Rust file at $file"
        lines=$(wc -l < "$file") || fail "could not count $file"
        count=$((count + lines))
    done
    grouped_total=$((grouped_total + count))
    check_limit "$label" "$count" "$limit"
}

# M1.3 assigns whole files. Add each new Rust path to exactly one group.
check_group 'Commands, configuration and paths' 1450 \
    src/main.rs src/config.rs src/fs.rs src/project.rs src/resolve.rs
check_group 'Profile lifecycle' 2250 src/profile.rs src/tools.rs src/proxy.rs
check_group 'Pi adapter' 450 src/pi.rs

# Include Rust paths through symlinks in the inventory to catch omissions.
find -L src -name '*.rs' \( -type f -o -type l \) -print0 | (
    while IFS= read -r -d '' file; do
        case ${grouped_files[$file]-} in
            1) grouped_files[$file]=0 ;;
            0) fail "duplicate Rust path $(printf '%q' "$file")" ;;
            *) fail "unclassified Rust file $(printf '%q' "$file")" ;;
        esac
    done
    for file in "${!grouped_files[@]}"; do
        [[ ${grouped_files[$file]} == 0 ]] || fail "scan missed $file"
    done
) || fail 'could not verify Rust file assignments'

# Recount independently using the original Linux CI physical-line command.
total=$(find src -type f -name '*.rs' -exec cat {} + | wc -l) || fail 'could not count all Rust lines'
[[ $grouped_total -eq $total ]] || fail "group sum $grouped_total differs from independent total $total"

check_limit 'M1.3 available budget' "$grouped_total" 4150
printf 'M1.3 frozen reserve: 850 lines\n'
check_limit 'P0 Rust total' "$total" 5000
printf 'P0 target: 4000 lines (advisory)\n'
if (( total > 4000 )); then
    printf 'P0 Rust is %d lines above the target.\n' "$((total - 4000))"
fi

exit "$status"

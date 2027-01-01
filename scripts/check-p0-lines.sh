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
    if [[ -n $limit ]]; then
        check_limit "$label" "$count" "$limit"
    else
        printf '%s: %d lines\n' "$label" "$count"
    fi
}

# Assign whole files. An empty limit reports the count without a group cap.
check_group 'Commands, configuration and paths' '' \
    src/main.rs src/config.rs src/fs.rs src/project.rs src/resolve.rs src/assets.rs src/report.rs
check_group 'Profile lifecycle' '' \
    src/profile.rs src/profile/diagnostics.rs src/profile/recovery.rs src/tools.rs src/proxy.rs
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

check_limit 'M1.5 stage total' "$grouped_total" 7750
review_at=6200
if (( grouped_total >= review_at )); then
    printf 'Review the M1.5 Rust budget at %d lines (advisory).\n' "$review_at"
fi
check_limit 'P0 Rust total' "$total" 8000
target=7000
printf 'P0 target: %d lines (advisory)\n' "$target"
if (( total > target )); then
    printf 'P0 Rust is %d lines above the target.\n' "$((total - target))"
fi

exit "$status"

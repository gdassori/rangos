# F40: run inside the live guest. Keep the one-time recovery key off the serial
# console, even when a later install step fails. The raw transcript lives only
# in a private directory on the guest's RAM filesystem, never in a host artifact.
private_install() (
    original=$(umask) || exit 125
    umask 077
    dir=$(mktemp -d) || exit 125
    trap 'rm -rf "$dir"' EXIT
    rc=0
    (umask "$original" && "$@") > "$dir/raw" 2>&1 || rc=$?

    # Validate the whole transcript before releasing any diagnostics. A successful
    # install must yield exactly one key. Early refusals may have none.
    if ! awk -v rc="$rc" -v keys="$dir/keys" '
        /os-data-init: recovery key/ {
            if (++seen > 1 || length($NF) != 24 || $NF ~ /[^A-HJ-NP-Z2-9]/) exit 1
            print $NF > keys
            next
        }
        { print }
        END { if (rc == 0 && seen != 1) exit 1 }
    ' "$dir/raw" > "$dir/safe"; then
        echo "private_install: unexpected recovery key output, transcript withheld" >&2
        exit 125
    fi
    if [ -s "$dir/keys" ]; then
        # A duplicate in another diagnostic (including stderr) must fail closed.
        found=0
        grep -Fq -f "$dir/keys" "$dir/safe" || found=$?
        if [ "$found" -ne 1 ]; then
            echo "private_install: recovery key check failed, transcript withheld" >&2
            exit 125
        fi
        echo "private_install: recovery key captured in guest"
    fi
    cat "$dir/safe" || exit 125
    exit "$rc"
)

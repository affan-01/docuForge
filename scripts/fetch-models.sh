#!/bin/sh
# Download the OCR models listed in models/manifests/*.toml and verify them.
#
# Usage: scripts/fetch-models.sh [--verify-only] [dest_dir]
#   dest_dir      where model files go (default: models/files, git-ignored)
#   --verify-only never download; only check files already in dest_dir
#
# Environment: MANIFEST_DIR overrides the manifest folder (used by tests).
#
# A file only appears under its final name after its size and SHA-256 match the
# manifest. A bad download is deleted and the script exits non-zero.
# Needs: curl, and sha256sum (or shasum). Works on Linux and Git Bash.

set -eu

verify_only=0
if [ "${1:-}" = "--verify-only" ]; then
    verify_only=1
    shift
fi

script_dir=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$script_dir/.." && pwd)
manifest_dir=${MANIFEST_DIR:-$root/models/manifests}
dest=${1:-$root/models/files}

if command -v sha256sum >/dev/null 2>&1; then
    sha256_of() { sha256sum "$1" | cut -d' ' -f1; }
elif command -v shasum >/dev/null 2>&1; then
    sha256_of() { shasum -a 256 "$1" | cut -d' ' -f1; }
else
    echo "error: need sha256sum or shasum" >&2
    exit 2
fi

# Read `key = "value"` or `key = 123` from a manifest. Only simple top-level
# lines are supported, which is all our manifests use.
field() {
    sed -n "s/^$1[[:space:]]*=[[:space:]]*\"\{0,1\}\([^\"#]*[^\"# ]\)\"\{0,1\}.*/\1/p" "$2" | head -n 1
}

# Succeeds only if $1 exists with the expected size ($2) and SHA-256 ($3).
matches() {
    [ -f "$1" ] || return 1
    [ "$(wc -c <"$1" | tr -d ' ')" = "$2" ] || return 1
    [ "$(sha256_of "$1")" = "$3" ]
}

mkdir -p "$dest"
failed=0
found=0

for manifest in "$manifest_dir"/*.toml; do
    [ -f "$manifest" ] || continue
    found=1
    name=$(field name "$manifest")
    file_name=$(field file_name "$manifest")
    url=$(field source_url "$manifest")
    size=$(field size_bytes "$manifest")
    sha=$(field sha256 "$manifest")

    if [ -z "$name" ] || [ -z "$file_name" ] || [ -z "$url" ] || [ -z "$size" ] || [ -z "$sha" ]; then
        echo "FAIL $manifest: missing name, file_name, source_url, size_bytes or sha256" >&2
        failed=1
        continue
    fi
    # Refuse path tricks like "../x" in a manifest.
    case "$file_name" in
        */* | *\\* | .*) echo "FAIL $name: unsafe file_name '$file_name'" >&2; failed=1; continue ;;
    esac
    case "$url" in
        https://*) ;;
        *) echo "FAIL $name: source_url must be https" >&2; failed=1; continue ;;
    esac

    target="$dest/$file_name"

    if matches "$target" "$size" "$sha"; then
        echo "ok   $name ($file_name verified)"
        continue
    fi
    if [ "$verify_only" = 1 ]; then
        echo "FAIL $name: $target is missing or does not match the manifest" >&2
        failed=1
        continue
    fi

    echo "get  $name -> $target"
    part="$target.part"
    rm -f "$part"
    if ! curl --fail --location --proto '=https' --silent --show-error -o "$part" "$url"; then
        echo "FAIL $name: download failed" >&2
        rm -f "$part"
        failed=1
        continue
    fi
    if matches "$part" "$size" "$sha"; then
        mv -f "$part" "$target"
        echo "ok   $name (downloaded and verified)"
    else
        echo "FAIL $name: downloaded file does not match size/sha256 in $manifest; deleted" >&2
        rm -f "$part"
        failed=1
    fi
done

if [ "$found" = 0 ]; then
    echo "error: no manifests found in $manifest_dir" >&2
    exit 2
fi
exit "$failed"

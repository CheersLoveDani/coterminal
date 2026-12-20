#!/bin/bash
# Test, build and publish a release from this machine: packaging/release.sh <version>
# On Windows it attaches coterminal.exe and coterminal_shell.dll; on macOS, the disk image.
# Run it on both to put both in one release: the first run tags and creates it, the second adds its files.
# Set DISCORD_WEBHOOK_URL to announce it on Discord when the release is created.
set -euo pipefail
cd "$(dirname "$0")/.."

version=${1:?usage: release.sh <version>}
tag="v$version"
in_cargo=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1 | tr -d '\r')
if [ "$version" != "$in_cargo" ]; then
    echo "release: Cargo.toml is at $in_cargo, not $version" >&2
    exit 1
fi
if [ -n "$(git status --porcelain)" ]; then
    echo "release: commit your changes first" >&2
    exit 1
fi
if git rev-parse -q --verify "refs/tags/$tag" >/dev/null && [ "$(git rev-parse "$tag^{commit}")" != "$(git rev-parse HEAD)" ]; then
    echo "release: $tag is already tagged on another commit" >&2
    exit 1
fi

case "$(uname -s)" in
    Darwin)
        cargo test
        packaging/check-windows.sh
        files=$(packaging/macos/build.sh | tail -1)
        ;;
    MINGW* | MSYS* | CYGWIN*)
        cargo test --workspace
        cargo build --release --workspace --locked
        # The app updates itself from these two files, by these exact names.
        files="target/release/coterminal.exe target/release/coterminal_shell.dll"
        ;;
    *)
        echo "release: run this on Windows or macOS" >&2
        exit 1
        ;;
esac

notes=$(mktemp)
trap 'rm -f "$notes"' EXIT
if [ -f "packaging/notes/$version.md" ]; then
    cp "packaging/notes/$version.md" "$notes"
else
    echo "Coterminal $version" > "$notes"
fi

# This is a fork, so say which repository: gh would otherwise pick the one it was forked from.
repo=$(git remote get-url origin | sed -E 's#^(https://github.com/|git@github.com:)##; s#\.git$##')
# From a detached checkout (a clean worktree), push the branch yourself first.
if git symbolic-ref -q HEAD >/dev/null; then
    git push origin HEAD
elif ! git branch -r --contains HEAD | grep -q .; then
    echo "release: this commit is on no pushed branch; push it first" >&2
    exit 1
fi
if ! git rev-parse -q --verify "refs/tags/$tag" >/dev/null; then
    git tag -a "$tag" -m "Coterminal $version"
fi
git push origin "$tag"

if gh release view "$tag" --repo "$repo" >/dev/null 2>&1; then
    # shellcheck disable=SC2086
    gh release upload "$tag" $files --repo "$repo" --clobber
    exit 0
fi
# shellcheck disable=SC2086
gh release create "$tag" $files --repo "$repo" --verify-tag --title "Coterminal $version" --notes-file "$notes"

if [ -z "${DISCORD_WEBHOOK_URL:-}" ]; then
    echo "release: no DISCORD_WEBHOOK_URL, so not announced on Discord"
    exit 0
fi
url="https://github.com/$repo/releases/tag/$tag"
jq -n --arg tag "$tag" --arg url "$url" --arg notes "$(head -c 1500 "$notes")" \
    '{content: ("**Coterminal " + $tag + "** is out. The app updates itself; restart when it offers.\n" + $url + "\n\n" + $notes), allowed_mentions: {parse: []}}' \
    | curl --fail-with-body -sS -H "Content-Type: application/json" -d @- "$DISCORD_WEBHOOK_URL"

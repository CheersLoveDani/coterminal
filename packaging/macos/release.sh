#!/bin/bash
# Test, build and publish a macOS release: packaging/macos/release.sh <version>
set -euo pipefail
cd "$(dirname "$0")/../.."

version=${1:?usage: release.sh <version>}
in_cargo=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
if [ "$version" != "$in_cargo" ]; then
    echo "release: Cargo.toml is at $in_cargo, not $version" >&2
    exit 1
fi
if [ -n "$(git status --porcelain)" ]; then
    echo "release: commit or stash your changes first" >&2
    exit 1
fi
if git rev-parse -q --verify "refs/tags/v$version" >/dev/null; then
    echo "release: v$version is already tagged" >&2
    exit 1
fi

cargo test
packaging/check-windows.sh
dmg=$(packaging/macos/build.sh | tail -1)

notes=$(mktemp)
trap 'rm -f "$notes"' EXIT
if [ -f "packaging/notes/$version.md" ]; then
    cp "packaging/notes/$version.md" "$notes"
else
    echo "Coterminal $version" > "$notes"
fi

# This is a fork, so say which repository: gh would otherwise pick the one it was forked from.
repo=$(git remote get-url origin | sed -E 's#^(https://github.com/|git@github.com:)##; s#\.git$##')
git push origin HEAD
git tag "v$version"
git push origin "v$version"
# The tag push also starts the Windows build, which may have made the release already.
gh release create "v$version" "$dmg" --repo "$repo" --verify-tag --title "Coterminal $version" --notes-file "$notes" \
    || gh release upload "v$version" "$dmg" --repo "$repo" --clobber

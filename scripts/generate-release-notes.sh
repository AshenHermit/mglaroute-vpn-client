#!/usr/bin/env bash
# scripts/generate-release-notes.sh
#
# WizardChat-style structured release notes for GitHub Releases.
#
#   ./scripts/generate-release-notes.sh <tag> [owner/repo]
#
# Produces `release-notes.md` in the current directory:
#   - pre-release banner when the tag looks like a pre-release
#   - a compare link against the previous tag
#   - commits grouped by Conventional Commit type:
#       New Features / Bug Fixes / Performance / Refactors / Documentation /
#       Chores & Internals / Other Changes
#   - each commit rendered as a clickable hash link
#   - a Build Status section from build-status-*.txt files
#
# Env:
#   REPO=owner/repo   overrides the repository used for links
#                     (default: derived from `git remote get-url origin`).

set -euo pipefail

tag=${1:?usage: generate-release-notes.sh <tag> [owner/repo]}
repo=${2:-${REPO:-}}

if [ -z "$repo" ]; then
  origin_url=$(git config --get remote.origin.url 2>/dev/null || echo "")
  # Handle git@github.com:owner/repo.git and https://github.com/owner/repo(.git)
  repo=$(printf '%s' "$origin_url" \
    | sed -E 's#^git@[^:]+:##; s#^https?://[^/]+/##; s#\.git$##' \
    | sed -nE 's#^([^/]+/[^/]+)$#\1#p' || echo "")
fi

base_url=${REPO_URL:-}
if [ -z "$base_url" ] && [ -n "$repo" ]; then
  base_url="https://github.com/$repo"
fi

previous_tag=$(git describe --tags --abbrev=0 "$tag^" 2>/dev/null || echo "")
range=${previous_tag:+$previous_tag..$tag}
range=${range:-$tag}

out=release-notes.md
: > "$out"

# Pre-release banner (e.g. v1.2.0-next.1, v1.2.0-rc.1, v1.2.0-beta).
if printf '%s' "$tag" | grep -Eq -- '-(next|rc|alpha|beta|pre)[.-]?'; then
  heading="Pre-release $tag"
  echo "> **This is a pre-release.** It may be unstable and is intended for testing purposes." >> "$out"
  echo "" >> "$out"
else
  heading="Release $tag"
fi

echo "## $heading" >> "$out"
echo "" >> "$out"

if [ -n "$base_url" ]; then
  if [ -n "$previous_tag" ]; then
    echo "Comparing [$previous_tag...$tag]($base_url/compare/$previous_tag...$tag)" >> "$out"
  else
    echo "First release." >> "$out"
  fi
else
  echo "Changes since ${previous_tag:-the beginning}." >> "$out"
fi
echo "" >> "$out"

commit_link() {
  # $1 = full sha, $2 = subject
  local short=${1:0:8}
  if [ -n "$base_url" ]; then
    printf -- '- %s ([%s](%s/commit/%s "%s"))' "$2" "$short" "$base_url" "$1" "$2"
  else
    printf -- '- %s (%s)' "$2" "$short"
  fi
}

# Group commits by Conventional Commit type. Uses a NUL/record separator so
# subjects containing spaces survive intact.
declare -A buckets=(
  [feat]="New Features"
  [fix]="Bug Fixes"
  [perf]="Performance"
  [refactor]="Refactors"
  [docs]="Documentation"
  [chore]="Chores & Internals"
  [ci]="Chores & Internals"
  [build]="Chores & Internals"
  [test]="Chores & Internals"
  [style]="Chores & Internals"
)
order=(feat fix perf refactor docs chore)

declare -A lines
other=""

while IFS=$'\x1f' read -r -d $'\x1e' sha subject; do
  # git emits a newline between records; strip leading whitespace off the sha.
  sha=${sha#$'\n'}
  sha=${sha//[$'\r\n\t ']/}
  [ -z "$sha" ] && continue
  subject=${subject%$'\n'}
  line=$(commit_link "$sha" "$subject")
  type=$(printf '%s' "$subject" \
    | sed -nE 's/^([a-zA-Z]+)(\([^)]*\))?!?:.*/\1/p' \
    | tr '[:upper:]' '[:lower:]')
  if [ -n "$type" ] && [ -n "${buckets[$type]:-}" ]; then
    lines[$type]+="$line"$'\n'
  else
    other+="$line"$'\n'
  fi
done < <(git log "$range" --no-merges --pretty=format:'%H%x1f%s%x1e')

for type in "${order[@]}"; do
  if [ -n "${lines[$type]:-}" ]; then
    echo "### ${buckets[$type]}" >> "$out"
    echo "" >> "$out"
    printf '%s' "${lines[$type]}" >> "$out"
    echo "" >> "$out"
  fi
done

if [ -n "$other" ]; then
  echo "### Other Changes" >> "$out"
  echo "" >> "$out"
  printf '%s' "$other" >> "$out"
  echo "" >> "$out"
fi

echo "## Build Status" >> "$out"
echo "" >> "$out"

for platform in windows linux; do
  case "$platform" in
    windows) label=Windows ;;
    linux) label=Linux ;;
  esac
  status_file="build-status-$platform.txt"
  if [ -f "$status_file" ]; then
    echo "- $label: $(cat "$status_file")" >> "$out"
  else
    echo "- $label: [MISSING]" >> "$out"
  fi
done

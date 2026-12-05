#!/usr/bin/env bash
# scripts/generate-release-notes.sh
#
# WizardChat-style structured release notes for GitHub Releases.
#
#   ./scripts/generate-release-notes.sh <tag> [owner/repo] [end_ref]
#
# `end_ref` defaults to `<tag>`; pass e.g. `main` to preview the notes for a
# range whose end is not a tag (compare link becomes `prev...main`).
#
# Produces `release-notes.md` in the current directory:
#   - pre-release banner when the tag looks like a pre-release
#   - a compare link against the previous tag
#   - commits grouped by Conventional Commit type:
#       New Features / Bug Fixes / Performance / Refactors / Documentation /
#       Chores & Internals / Other Changes
#   - each commit rendered as a clickable hash link
#   - a Pull Requests section listing merged PRs
#   - a Build Status section from build-status-*.txt files
#
# Env:
#   REPO=owner/repo   overrides the repository used for links
#                     (default: derived from `git remote get-url origin`).

set -euo pipefail

tag=${1:?usage: generate-release-notes.sh <tag> [owner/repo] [end_ref]}
repo=${2:-${REPO:-}}
end_ref=${3:-$tag}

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
if [ "$end_ref" != "$tag" ]; then
  # Explicit range preview (e.g. `v0.2.4 main`): compare tag..end_ref.
  range="$tag..$end_ref"
  compare_from="$tag"
else
  range=${previous_tag:+$previous_tag..$end_ref}
  range=${range:-$end_ref}
  compare_from="$previous_tag"
fi

out=release-notes.md
: > "$out"

# Pre-release banner (e.g. v1.2.0-next.1, v1.2.0-rc.1, v1.2.0-beta).
if printf '%s' "$tag" | grep -Eq -- '-(next|rc|alpha|beta|pre)[.-]?'; then
  heading="Pre-release $tag"
  echo "> **This is a pre-release.** It may be unstable and is intended for testing purposes." >> "$out"
  echo "" >> "$out"
elif [ "$end_ref" != "$tag" ]; then
  heading="Release $tag → $end_ref"
else
  heading="Release $tag"
fi

echo "## $heading" >> "$out"
echo "" >> "$out"

if [ -n "$base_url" ]; then
  if [ -n "$compare_from" ]; then
    echo "Comparing [$compare_from...$end_ref]($base_url/compare/$compare_from...$end_ref)" >> "$out"
  else
    echo "First release." >> "$out"
  fi
else
  echo "Changes since ${compare_from:-the beginning}." >> "$out"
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
# Ordered list of headings; several types may map to the same heading.
headings=(feat fix perf refactor docs chore)
declare -A heading_of=(
  [feat]="New Features" [fix]="Bug Fixes" [perf]="Performance"
  [refactor]="Refactors" [docs]="Documentation"
  [chore]="Chores & Internals" [ci]="Chores & Internals"
  [build]="Chores & Internals" [test]="Chores & Internals"
  [style]="Chores & Internals"
)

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
  heading=""
  if [ -n "$type" ]; then
    heading=${heading_of[$type]:-}
  fi
  if [ -n "$heading" ]; then
    lines[$heading]+="$line"$'\n'
  else
    other+="$line"$'\n'
  fi
done < <(git log "$range" --no-merges --pretty=format:'%H%x1f%s%x1e')

for key in "${headings[@]}"; do
  heading=${heading_of[$key]}
  if [ -n "${lines[$heading]:-}" ]; then
    echo "### $heading" >> "$out"
    echo "" >> "$out"
    printf '%s' "${lines[$heading]}" >> "$out"
    echo "" >> "$out"
    unset 'lines[$heading]'
  fi
done

if [ -n "$other" ]; then
  echo "### Other Changes" >> "$out"
  echo "" >> "$out"
  printf '%s' "$other" >> "$out"
  echo "" >> "$out"
fi

# Pull requests merged in this range (GitHub "Merge pull request #N from ...").
# Titles are fetched with `gh`; falls back to the branch ref when gh is
# unavailable (offline, unauthenticated) or the PR cannot be read.
prs=""
while IFS= read -r pr_num; do
  [ -z "$pr_num" ] && continue
  title=$(gh pr view "$pr_num" --json title --jq .title 2>/dev/null < /dev/null || echo "")
  if [ -n "$base_url" ]; then
    if [ -n "$title" ]; then
      prs+="- #$pr_num: $title ([#$pr_num]($base_url/pull/$pr_num))"$'\n'
    else
      prs+="- #$pr_num ([#$pr_num]($base_url/pull/$pr_num))"$'\n'
    fi
  else
    if [ -n "$title" ]; then
      prs+="- #$pr_num: $title"$'\n'
    else
      prs+="- #$pr_num"$'\n'
    fi
  fi
done < <(
  git log "$range" --merges --pretty=format:'%s%n' \
    | sed -nE 's/^Merge pull request #([0-9]+) from .*/\1/p'
)

if [ -n "$prs" ]; then
  echo "### Pull Requests" >> "$out"
  echo "" >> "$out"
  printf '%s' "$prs" >> "$out"
  echo "" >> "$out"
fi

echo "## Build Status" >> "$out"
echo "" >> "$out"

for platform in windows linux android; do
  case "$platform" in
    windows) label=Windows ;;
    linux) label=Linux ;;
    android) label=Android ;;
  esac
  status_file="build-status-$platform.txt"
  if [ -f "$status_file" ]; then
    echo "- $label: $(cat "$status_file")" >> "$out"
  else
    echo "- $label: [MISSING]" >> "$out"
  fi
done

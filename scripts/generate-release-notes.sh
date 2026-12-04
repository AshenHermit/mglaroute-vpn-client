#!/usr/bin/env bash
# scripts/generate-release-notes.sh

set -euo pipefail

tag=$1
previous_tag=$(git describe --tags --abbrev=0 "$tag^" 2>/dev/null || echo "")

echo "# Release $tag" > release-notes.md
echo "" >> release-notes.md

if [ -n "$previous_tag" ]; then
  echo "## Changes since $previous_tag" >> release-notes.md
  echo "" >> release-notes.md
  git log "$previous_tag..$tag" --pretty=format:"- %s (%h)" >> release-notes.md
else
  echo "## Initial Release" >> release-notes.md
  echo "" >> release-notes.md
  git log "$tag" --pretty=format:"- %s (%h)" >> release-notes.md
fi

echo "" >> release-notes.md
echo "## Build Status" >> release-notes.md
echo "" >> release-notes.md

if [ -f "build-status-windows.txt" ]; then
    echo "- Windows: $(cat build-status-windows.txt)" >> release-notes.md
else
    echo "- Windows: [MISSING]" >> release-notes.md
fi

if [ -f "build-status-linux.txt" ]; then
    echo "- Linux: $(cat build-status-linux.txt)" >> release-notes.md
else
    echo "- Linux: [MISSING]" >> release-notes.md
fi

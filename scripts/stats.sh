#!/usr/bin/env bash
# How Top Drawer is being found: release downloads (once there are
# releases), per-day views and clones for the last 14 days (all GitHub
# keeps), top referrers, stars. Needs the GitHub CLI, logged in as someone
# who can push to the repository: traffic is shown to nobody else.
set -euo pipefail
REPO=${1:-tinpotnick/topdrawer}

echo "Release downloads"
gh api "repos/$REPO/releases" --paginate --jq '
  .[] | select(.draft | not)
  | "  \(.tag_name)  (\(.published_at[:10]))",
    (.assets[] | "    \(.download_count | tostring | (" " * (6 - length)) + .)  \(.name)"),
    "    \([.assets[].download_count] | add // 0 | tostring | (" " * (6 - length)) + .)  total"' | grep . || echo "  none published yet"

echo
echo "Last 14 days"
gh api "repos/$REPO/traffic/views" --jq '
  (([.views[].count] | max) // 1) as $max |
  "  page views:",
  (.views[] | "    \(.timestamp[:10])  \(.count | tostring | (" " * (4 - length)) + .) views   \(.uniques) uniques  \("#" * (if .count == 0 then 0 else [((.count * 30 / $max) | floor), 1] | max end))"),
  "  total      \(.count | tostring | (" " * (4 - length)) + .) views   \(.uniques) uniques"'
gh api "repos/$REPO/traffic/clones" --jq '
  (([.clones[].count] | max) // 1) as $max |
  "  clones:",
  (.clones[] | "    \(.timestamp[:10])  \(.count | tostring | (" " * (4 - length)) + .) clones  \(.uniques) uniques  \("#" * (if .count == 0 then 0 else [((.count * 30 / $max) | floor), 1] | max end))"),
  "  total      \(.count | tostring | (" " * (4 - length)) + .) clones  \(.uniques) uniques"'
echo "  top referrers:"
gh api "repos/$REPO/traffic/popular/referrers" --jq '.[] | "    \(.count)  \(.referrer)"' | grep . || echo "    none"

echo
gh api "repos/$REPO" --jq '"Stars \(.stargazers_count)   forks \(.forks_count)   watchers \(.subscribers_count)   open issues \(.open_issues_count)"'

set shell := ["bash", "-c"]

default:
    @just --list

# Both test suites, as before a commit (CLAUDE.md).
test:
    cargo test
    cd app && npm run test:screens

# Release downloads, 14 days of views and clones, referrers, stars. Needs `gh`, logged in.
stats:
    scripts/stats.sh

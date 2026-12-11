#!/usr/bin/env bash
# Runs the test suites: all of them, or the ones named.
#   tests/run.sh                    unit, integration, install, e2e
#   tests/run.sh unit integration   just those
# install/install.ps1 is Windows only and needs desktop/bundle.sh first, so CI runs it there.
set -eu
cd "$(dirname "$0")/.."
suites=("$@")
[ $# -gt 0 ] || suites=(unit integration install e2e)
for suite in "${suites[@]}"; do
    echo "== $suite"
    case $suite in
    unit) cargo test --locked --bins ;;
    integration) cargo test --locked --test integration ;;
    install) tests/install/install.sh ;;
    e2e) tests/e2e/e2e.sh ;;
    *)
        echo "unknown suite $suite: unit, integration, install or e2e" >&2
        exit 2
        ;;
    esac
done

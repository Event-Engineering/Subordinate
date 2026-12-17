#!/usr/bin/env bash
# Builds and tests the Companion module, then packages it:
#   companion-module/event-engineering-subordinate-<version>.tgz   (import in Companion → Modules)
#   assets/companion/subordinate-companion.tgz                     (embedded in the app, offered from
#                                                                   Settings → App; commit it when it changes)
# Needs Node 22 or newer.
set -euo pipefail
cd "$(dirname "$0")/../companion-module"
npm ci --no-audit --no-fund
npm test
rm -f ./*.tgz
npx companion-module-build
mkdir -p ../assets/companion
cp ./event-engineering-subordinate-*.tgz ../assets/companion/subordinate-companion.tgz
ls -la ../assets/companion/

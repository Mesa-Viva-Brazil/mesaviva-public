#!/bin/sh
# Test accounts for the browser suite (tools/e2e/check.mjs), in the LOCAL database only.
#   tester    superadmin: every restaurant and page, the demo list on /
#   qa-staff  staff of casa-oliva: the staff tablet only
#   qa-owner  owner of casa-oliva-a: that restaurant only
# Run after migrations (and tests/load-fixture.sh):  sh tests/qa-users.sh
set -e
cd "$(dirname "$0")/.."
A=./bin/mesaviva-admin
printf 'local-test-463cb04d30fd\n' | $A user set tester --local --stdin
$A user super tester on --local
printf 'local-test-51a064086eed\n' | $A user set qa-staff --local --stdin
$A user grant qa-staff casa-oliva staff --local
printf 'local-test-b149b61dcbe0\n' | $A user set qa-owner --local --stdin
$A user grant qa-owner casa-oliva-a owner --local

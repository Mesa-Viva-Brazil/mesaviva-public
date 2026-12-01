#!/bin/sh
# Test accounts for the browser suite (tools/e2e/check.mjs), in the LOCAL database only.
#   tester    superadmin: every restaurant and page, the demo list on /
#   qa-staff  staff of casa-oliva: the staff tablet only
#   qa-owner  owner of casa-oliva-a: that restaurant only
# Run after migrations (and tests/load-fixture.sh):  sh tests/qa-users.sh
# Passwords: taken from QA_PASS / QA_STAFF_PASS / QA_OWNER_PASS if set, else random per run.
# They are written to .qa.env (gitignored, mode 600), which tools/e2e/check.mjs reads.
set -e
cd "$(dirname "$0")/.."
A=./bin/mesaviva-admin
rnd() { openssl rand -hex 12; }
QA_PASS=${QA_PASS:-$(rnd)}; QA_STAFF_PASS=${QA_STAFF_PASS:-$(rnd)}; QA_OWNER_PASS=${QA_OWNER_PASS:-$(rnd)}
umask 077
printf 'QA_USER=tester\nQA_PASS=%s\nQA_STAFF_USER=qa-staff\nQA_STAFF_PASS=%s\nQA_OWNER_USER=qa-owner\nQA_OWNER_PASS=%s\n' \
  "$QA_PASS" "$QA_STAFF_PASS" "$QA_OWNER_PASS" > .qa.env
printf '%s\n' "$QA_PASS" | $A user set tester --local --stdin
$A user super tester on --local
printf '%s\n' "$QA_STAFF_PASS" | $A user set qa-staff --local --stdin
$A user grant qa-staff casa-oliva staff --local
printf '%s\n' "$QA_OWNER_PASS" | $A user set qa-owner --local --stdin
$A user grant qa-owner casa-oliva-a owner --local

// Revocation checks: a revoked role or deleted account cannot write, even while its session
// is still in the 60 s Cache API entry. Run LAST: it deletes qa-staff (tests/qa-users.sh recreates it).
//   BASE=http://127.0.0.1:8787 node tools/e2e/revocation.mjs
import { chromium } from 'playwright-core';
import fs from 'node:fs';
import { execFileSync } from 'node:child_process';
const BASE = process.env.BASE;
const env = Object.fromEntries(fs.readFileSync(new URL('../../.qa.env', import.meta.url), 'utf8').trim().split('\n').map(l => l.split(/=(.*)/s).slice(0, 2)));
const admin = (...a) => execFileSync('./bin/mesaviva-admin', [...a, '--local'], { cwd: new URL('../..', import.meta.url).pathname, stdio: 'pipe' }).toString();
const out = []; const rec = (n, ok, d = '') => { out.push(ok); console.log((ok ? 'PASS ' : 'FAIL ') + n + (d ? '  ' + d : '')); };
const sleep = ms => new Promise(r => setTimeout(r, ms));

const browser = await chromium.launch({ headless: true });
async function signedIn(user, pass) {
  const ctx = await browser.newContext({ baseURL: BASE, locale: 'pt-BR' });
  const page = await ctx.newPage();
  await page.goto('/login'); await page.fill('#username', user); await page.fill('#password', pass);
  await Promise.all([page.waitForURL(u => !u.pathname.startsWith('/login')), page.click('button[type=submit]')]);
  return { ctx, page };
}
const api = (page, method, path, body) => page.evaluate(async ([m, p, b]) => {
  const r = await fetch(p, { method: m, headers: b ? { 'content-type': 'application/json' } : {}, body: b ? JSON.stringify(b) : undefined });
  return r.status;
}, [method, path, body]);

// ---- Phase 3: role revoked -> writes refused at once, reads expire within 60 s ----
{
  const { ctx, page } = await signedIn(env.QA_STAFF_USER, env.QA_STAFF_PASS);
  const feed1 = await api(page, 'GET', '/api/staff/casa-oliva/feed');
  const w1 = await api(page, 'POST', '/api/staff/casa-oliva/ack', { kind: 'call', id: 'nope' });
  rec('staff can read the feed and reach the write handler before revocation', feed1 === 200 && w1 !== 401 && w1 !== 403, `feed=${feed1} write=${w1}`);
  admin('user', 'revoke', env.QA_STAFF_USER, 'casa-oliva');
  const w2 = await api(page, 'POST', '/api/staff/casa-oliva/ack', { kind: 'call', id: 'nope' });
  rec('revoked role: write refused immediately (403)', w2 === 403, `write=${w2}`);
  const feed2 = await api(page, 'GET', '/api/staff/casa-oliva/feed');
  rec('revoked role: cached read may still answer (documented <= 60 s)', [200, 403].includes(feed2), `feed=${feed2}`);
  admin('user', 'grant', env.QA_STAFF_USER, 'casa-oliva', 'staff');
  const w3 = await api(page, 'POST', '/api/staff/casa-oliva/ack', { kind: 'call', id: 'nope' });
  rec('re-granted role: write allowed again', w3 !== 401 && w3 !== 403, `write=${w3}`);
  admin('user', 'delete', env.QA_STAFF_USER);
  const w4 = await api(page, 'POST', '/api/staff/casa-oliva/ack', { kind: 'call', id: 'nope' });
  rec('deleted account: write refused immediately (401)', w4 === 401, `write=${w4}`);
  await ctx.close();
}
await browser.close();
console.log(`\n${out.filter(Boolean).length}/${out.length} passed`);
process.exit(out.every(Boolean) ? 0 : 1);

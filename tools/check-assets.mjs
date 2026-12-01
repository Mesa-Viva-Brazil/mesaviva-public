// 3D asset check (no dependencies): every dish with a model in the seed migrations has its
// .glb (web + Android AR), .usdz (iPhone AR), poster and spin; files stay within the phone
// budget; and the model's real-world width matches the menu's size_cm (life-size AR).
//   node tools/check-assets.mjs        exits 1 on any failure
import fs from 'node:fs';
const root = new URL('..', import.meta.url).pathname;
const BUDGET = { glb: 1.2e6, usdz: 3.5e6 };
const TOL = 0.10; // ±10 % of the declared width
const fails = [];
const ok = (cond, msg) => { console.log((cond ? 'PASS ' : 'FAIL ') + msg); if (!cond) fails.push(msg); };

// (model, size_cm) pairs from the dishes INSERTs
const dishes = new Map();
for (const f of fs.readdirSync(root + 'migrations').filter(f => f.endsWith('.sql'))) {
  const sql = fs.readFileSync(root + 'migrations/' + f, 'utf8');
  for (const m of sql.matchAll(/INSERT INTO dishes\(([^)]*)\) VALUES\((.*)\);/g)) {
    const cols = m[1].split(','), vals = m[2].match(/'(?:[^']|'')*'|[^,]+/g).map(v => v.trim());
    const row = Object.fromEntries(cols.map((c, i) => [c.trim(), vals[i]]));
    if (row.model && row.model !== 'NULL') dishes.set(row.model.replace(/'/g, ''), row.size_cm === 'NULL' ? null : +row.size_cm);
  }
}
ok(dishes.size > 0, `found ${dishes.size} dishes with a 3D model in migrations/`);

function glbWidthM(buf) {
  if (buf.readUInt32LE(0) !== 0x46546c67) throw new Error('not a glb');
  const json = JSON.parse(buf.subarray(20, 20 + buf.readUInt32LE(12)).toString('utf8'));
  let w = 0;
  const walk = (i, s) => {
    const n = json.nodes[i], sc = n.scale || [1, 1, 1], k = [s[0] * sc[0], s[1] * sc[1], s[2] * sc[2]];
    if (n.matrix) { const m = n.matrix; k[0] *= Math.hypot(m[0], m[1], m[2]); k[2] *= Math.hypot(m[8], m[9], m[10]); }
    if (n.mesh != null) for (const p of json.meshes[n.mesh].primitives) {
      const a = json.accessors[p.attributes.POSITION];
      if (a.min && a.max) w = Math.max(w, (a.max[0] - a.min[0]) * Math.abs(k[0]), (a.max[2] - a.min[2]) * Math.abs(k[2]));
    }
    for (const c of n.children || []) walk(c, k);
  };
  for (const i of json.scenes[json.scene || 0].nodes) walk(i, [1, 1, 1]);
  return w;
}

for (const [model, cm] of dishes) {
  const p = ext => `${root}static/${ext === 'webp-poster' ? 'posters' : ext === 'webp-spin' ? 'spins' : 'models'}/${model}.${ext.startsWith('webp') ? 'webp' : ext}`;
  for (const ext of ['glb', 'usdz', 'webp-poster', 'webp-spin']) ok(fs.existsSync(p(ext)), `${model}: ${ext.replace('webp-', '')} file exists`);
  for (const ext of ['glb', 'usdz']) if (fs.existsSync(p(ext))) {
    const size = fs.statSync(p(ext)).size;
    ok(size <= BUDGET[ext], `${model}.${ext}: ${(size / 1e6).toFixed(2)} MB within ${(BUDGET[ext] / 1e6).toFixed(1)} MB`);
  }
  if (fs.existsSync(p('glb'))) {
    const w = glbWidthM(fs.readFileSync(p('glb'))) * 100;
    if (cm == null) ok(false, `${model}: size_cm missing in the seed (needed for life-size AR)`);
    else ok(Math.abs(w - cm) <= cm * TOL, `${model}: model is ${w.toFixed(1)} cm wide, menu says ${cm} cm (±${TOL * 100}%)`);
  }
}
console.log(fails.length ? `\n${fails.length} failed` : '\nall asset checks passed');
process.exit(fails.length ? 1 : 0);

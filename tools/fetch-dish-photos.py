"""Candidate free-licensed dish photos from Wikimedia Commons (CC / public domain).
  python3 tools/fetch-dish-photos.py            -> assets-src/photos/cand/<dish>-<n>.jpg + cand.json
  python3 tools/fetch-dish-photos.py pick <dish> <n>  -> static/photos/<dish>.webp (800px) + credits
Real restaurants replace these with their own photos."""
import html, json, os, re, subprocess, sys, time, urllib.parse, urllib.request
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
CAND = os.path.join(ROOT, 'assets-src', 'photos', 'cand'); os.makedirs(CAND, exist_ok=True)
OUT = os.path.join(ROOT, 'static', 'photos'); os.makedirs(OUT, exist_ok=True)
UA = {'User-Agent': 'MesaViva-demo/1.0 (prototype; credits shown on site)'}
Q = {
  'parmegiana': 'parmigiana chicken fries rice plate', 'risoto-funghi': 'mushroom risotto plate',
  'polvo': 'grilled octopus potatoes plate', 'picanha': 'picanha grilled sliced',
  'pudim': 'pudim de leite', 'petit-gateau': 'chocolate fondant ice cream plate',
  'limonada': 'lemonade glass mint', 'vinho': 'glass of red wine table', 'espresso': 'espresso cup saucer',
}
def get(url):
    for a in range(4):
        try: return urllib.request.urlopen(urllib.request.Request(url, headers=UA), timeout=40).read()
        except urllib.error.HTTPError as e:
            if e.code in (429, 503): time.sleep(5 * (a + 1)); continue
            raise
strip = lambda s: html.unescape(re.sub(r'<[^>]+>', '', s or '')).strip()
def search(q):
    url = 'https://commons.wikimedia.org/w/api.php?' + urllib.parse.urlencode({'action': 'query', 'format': 'json', 'generator': 'search',
        'gsrnamespace': 6, 'gsrlimit': 25, 'gsrsearch': f'{q} filetype:bitmap -painting -drawing -illustration',
        'prop': 'imageinfo', 'iiprop': 'url|size|mime|extmetadata', 'iiurlwidth': 800})
    return sorted(json.loads(get(url)).get('query', {}).get('pages', {}).values(), key=lambda p: p.get('index', 99))
if len(sys.argv) > 1 and sys.argv[1] == 'pick':
    d, n = sys.argv[2], sys.argv[3]
    c = json.load(open(os.path.join(CAND, 'cand.json')))[f'{d}-{n}']
    subprocess.run(['cwebp', '-quiet', '-q', '78', '-resize', '800', '0', os.path.join(CAND, f'{d}-{n}.jpg'), '-o', os.path.join(OUT, f'{d}.webp')], check=True)
    cp = os.path.join(OUT, 'credits.json'); cr = json.load(open(cp)) if os.path.exists(cp) else {}
    cr[d] = c; json.dump(cr, open(cp, 'w'), ensure_ascii=False, indent=1); print('picked', d, c['title']); sys.exit()
cp0 = os.path.join(CAND, 'cand.json'); cands = json.load(open(cp0)) if os.path.exists(cp0) else {}
ONLY = sys.argv[1:]  # optional: dish=query overrides for a re-run
if ONLY: Q = dict(a.split('=', 1) for a in ONLY)
for d, q in Q.items():
    for k in [k for k in cands if k.rsplit('-', 1)[0] == d]: del cands[k]
    n = 0
    for p in search(q):
        ii = (p.get('imageinfo') or [{}])[0]; w, h = ii.get('width', 0), ii.get('height', 0)
        if ii.get('mime') != 'image/jpeg' or w < 800 or not h or not (0.95 <= w / h <= 1.9): continue
        m = ii.get('extmetadata', {}); lic = strip(m.get('LicenseShortName', {}).get('value'))
        if not lic or 'NC' in lic or 'ND' in lic: continue
        n += 1; open(os.path.join(CAND, f'{d}-{n}.jpg'), 'wb').write(get(ii['thumburl']))
        cands[f'{d}-{n}'] = {'title': p['title'], 'page': ii.get('descriptionurl'), 'author': strip(m.get('Artist', {}).get('value'))[:80], 'license': lic}
        if n == 4: break
    print(d, n); time.sleep(1)
json.dump(cands, open(os.path.join(CAND, 'cand.json'), 'w'), ensure_ascii=False, indent=1)

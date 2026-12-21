# Test client: download the pinned game files and check every file against its SHA-1.
# Usage: python3 -I prep.py DIR      (setup.sh calls this)
import hashlib, json, os, sys, urllib.request
from concurrent.futures import ThreadPoolExecutor

MC = '26.3'                 # from Mojang's official version manifest
FABRIC_LOADER = '0.20.1'    # from Fabric's official meta server
MODS = {                    # file URL: SHA-1
    'https://maven.fabricmc.net/net/fabricmc/fabric-api/fabric-api/0.167.0+26.3/fabric-api-0.167.0+26.3.jar': '5784ccebbac7ad1729da9c4f7207d2f2e96e73ee',
    'https://cdn.modrinth.com/data/KcpXWngB/versions/huKwMeg8/minescript-fabric-26.3-5.0.jar': '79050bfbff91c84ff3f4b14cba6279d4ff9337d8',
}

root = sys.argv[1]
def read(url): return urllib.request.urlopen(url, timeout=60).read()
def check(data, sha1, url):
    if hashlib.sha1(data).hexdigest() != sha1: raise SystemExit('checksum mismatch: ' + url)
    return data
def get(url, path, sha1=None):
    if os.path.exists(path): return
    data = read(url)
    check(data, sha1 or read(url + '.sha1').decode().split()[0], url)   # no hash given: use the one published next to the file
    os.makedirs(os.path.dirname(path), exist_ok=True)
    open(path, 'wb').write(data)

manifest = json.loads(read('https://piston-meta.mojang.com/mc/game/version_manifest_v2.json'))
entry = next(v for v in manifest['versions'] if v['id'] == MC)
version = json.loads(check(read(entry['url']), entry['sha1'], entry['url']))
def on_linux(rules): return not rules or any(r['action'] == 'allow' and r.get('os', {}).get('name') in (None, 'linux') for r in rules)

jobs, classpath = [], []
for lib in version['libraries']:
    if on_linux(lib.get('rules')):
        a = lib['downloads']['artifact']; path = os.path.join(root, 'libraries', a['path'])
        jobs.append((a['url'], path, a['sha1'])); classpath.append(path)
c = version['downloads']['client']; path = os.path.join(root, 'versions', MC, MC + '.jar')
jobs.append((c['url'], path, c['sha1'])); classpath.append(path)
index = version['assetIndex']; index_path = os.path.join(root, 'assets', 'indexes', index['id'] + '.json')
get(index['url'], index_path, index['sha1'])
for name, obj in json.load(open(index_path))['objects'].items():
    if not name.startswith(('minecraft/sounds/', 'minecraft/lang/')):   # sounds and other languages are not needed
        h = obj['hash']; jobs.append(('https://resources.download.minecraft.net/%s/%s' % (h[:2], h), os.path.join(root, 'assets', 'objects', h[:2], h), h))
fabric = json.loads(read('https://meta.fabricmc.net/v2/versions/loader/%s/%s/profile/json' % (MC, FABRIC_LOADER)))
for lib in fabric['libraries']:
    g, a, v = lib['name'].split(':'); rel = '%s/%s/%s/%s-%s.jar' % (g.replace('.', '/'), a, v, a, v)
    path = os.path.join(root, 'libraries', rel); jobs.append((lib['url'] + rel, path, lib.get('sha1'))); classpath.insert(0, path)
for url, sha1 in MODS.items(): jobs.append((url, os.path.join(root, 'mods', url.rsplit('/', 1)[1]), sha1))

with ThreadPoolExecutor(16) as pool: list(pool.map(lambda job: get(*job), jobs))
open(os.path.join(root, 'classpath.txt'), 'w').write(':'.join(classpath))
open(os.path.join(root, 'asset-index.txt'), 'w').write(index['id'])
print('Game files ready in', root)

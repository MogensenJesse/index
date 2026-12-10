"""Read-only viewer for Adobe Bridge's preview cache. It never writes to Bridge's files.

    py -3 viewer.py [cache_dir]           serve http://127.0.0.1:8765
    py -3 viewer.py --check [cache_dir]   check that cached previews map to database rows

cache_dir defaults to the newest %APPDATA%\\Adobe\\Bridge\\Cache\\v<N> folder.
Building missing previews needs BridgeViewerHelper.jsx installed as a Bridge startup script.
"""
import glob, json, os, re, sqlite3, sys, tempfile, time, urllib.parse, webbrowser
from contextlib import closing
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

SIZES = ('256', '1024', 'full')  # Bridge's folder names; '1024' holds 2048 px previews, 'full' only 100% views
PREFIX = 'bridge:fs:file:///'
HERE = Path(__file__).parent
JOBS = Path(tempfile.gettempdir(), 'bridge-viewer-jobs')  # must match BridgeViewerHelper.jsx
# Photos and video only: sidecars (.xmp), .acr and other files never get previews.
MEDIA = "(mimeType LIKE 'image/%' OR mimeType LIKE 'video/%' OR mimeType = 'application/mp4')"


def find_cache():
    dirs = glob.glob(os.path.expandvars(r'%APPDATA%\Adobe\Bridge\Cache\v*'))
    dirs = [d for d in dirs if os.path.isfile(os.path.join(d, 'data', 'store'))]
    if not dirs:
        sys.exit('No Bridge cache found. Pass the cache folder (the one holding data\\store) as an argument.')
    return max(dirs, key=lambda d: int(re.sub(r'\D', '', os.path.basename(d)) or 0))


def query(sql, args=()):
    # Bridge keeps a write transaction open that a normal reader sees as a crash leftover and tries to roll
    # back. immutable=1 takes no locks and never touches Bridge's journal.
    # ponytail: a read during a Bridge write can see half-written pages; we retry once, then fail the request.
    uri = Path(ROOT, 'data', 'store').as_uri() + '?immutable=1'
    for attempt in (0, 1):
        try:
            with closing(sqlite3.connect(uri, uri=True)) as db:
                return db.execute(sql, args).fetchall()
        except sqlite3.DatabaseError:
            if attempt:
                raise


def cache_file(name, parent, parent_hash, size):
    # Bridge's folder key: first 8 chars of the URL-encoded folder name + the parent path hash as 8 hex digits.
    folder = os.path.join(ROOT, size, parent.rsplit('/', 1)[-1][:8] + format(parent_hash, '08X'))
    for ext in ('.jpg', '.png'):  # PNG for sources with transparency
        p = os.path.join(folder, name + ext)
        if os.path.isfile(p):
            return p


def display(path):
    return urllib.parse.unquote(path[len(PREFIX):]) if path.startswith(PREFIX) else path


def folders():
    rows = query(f"""SELECT parentPath, COUNT(*) FROM FileSystem_Nodes WHERE {MEDIA}
                     GROUP BY parentPathHash, parentPath ORDER BY parentPath COLLATE NOCASE""")
    return [{'path': p, 'display': display(p), 'count': n} for p, n in rows]


def files(folder):
    rows = query(f"""SELECT id, name, parentPath, parentPathHash, rating, label, rotation FROM FileSystem_Nodes
                     WHERE parentPath = ? AND {MEDIA} ORDER BY COALESCE(sortName, name)""", (folder,))
    out = []
    for id_, name, parent, phash, rating, label, rotation in rows:
        sizes = {}
        for s in SIZES:
            p = cache_file(name, parent, phash, s)
            if p:
                sizes[s] = int(os.path.getmtime(p))  # used as a cache-busting version in the image URL
        out.append({'id': id_, 'name': name, 'rating': rating or 0, 'label': label, 'rotation': rotation or 1,
                    'sizes': sizes})
    return out


def age(p):
    try:
        return time.time() - p.stat().st_mtime
    except FileNotFoundError:  # the helper just picked it up
        return 0


def helper_status():
    # A job the helper hasn't picked up after 5 s means Bridge or the helper script isn't running.
    err = JOBS / 'last-error.log'
    return {'waiting': any(age(p) > 5 for p in JOBS.glob('*.txt')),
            'error': err.read_text('utf-8', 'replace') if err.exists() else None}


def build(folder):
    path = display(folder)
    if not folder.startswith(PREFIX) or not os.path.isdir(path):
        raise ValueError(f'Not a folder: {path}')
    JOBS.mkdir(exist_ok=True)
    (JOBS / 'last-error.log').unlink(missing_ok=True)
    tmp = JOBS / f'{time.time_ns()}.tmp'
    tmp.write_text(path, 'utf-8')
    tmp.rename(tmp.with_suffix('.txt'))  # the helper only reads .txt, so it never sees a half-written job


class Handler(BaseHTTPRequestHandler):
    def do_GET(self):
        url = urllib.parse.urlsplit(self.path)
        try:
            if url.path == '/':
                return self.send(200, (HERE / 'index.html').read_bytes(), 'text/html; charset=utf-8')
            if url.path == '/api/folders':
                return self.json(folders())
            if url.path == '/api/files':
                folder = urllib.parse.parse_qs(url.query).get('folder', [''])[0]
                return self.json({'files': files(folder), **helper_status()})
            m = re.fullmatch(r'/img/(256|1024|full)/(\d+)', url.path)
            if m:
                row = query('SELECT name, parentPath, parentPathHash FROM FileSystem_Nodes WHERE id = ?',
                            (int(m[2]),))
                p = row and cache_file(*row[0], m[1])
                if not p:
                    return self.send(404, b'not cached', 'text/plain')
                # The URL carries ?v=<mtime>, so a regenerated preview gets a new URL.
                return self.send(200, Path(p).read_bytes(), 'image/png' if p.endswith('.png') else 'image/jpeg',
                                 {'Cache-Control': 'max-age=31536000, immutable'})
            self.send(404, b'not found', 'text/plain')
        except ConnectionError:
            pass  # the browser dropped a lazy-loaded image it no longer needs
        except sqlite3.DatabaseError as e:
            self.send(503, f'Bridge cache busy, retry: {e}'.encode(), 'text/plain')
        except OSError as e:  # e.g. Bridge purged the preview between lookup and read
            self.send(500, str(e).encode(), 'text/plain')

    def do_POST(self):
        # Requiring a custom header forces a CORS preflight, so other web pages can't post jobs here.
        if self.path != '/api/build' or self.headers.get('X-Viewer') != '1':
            return self.send(403, b'forbidden', 'text/plain')
        try:
            build(json.loads(self.rfile.read(int(self.headers.get('Content-Length', 0))))['folder'])
            self.json({'ok': True})
        except (ValueError, KeyError, TypeError, OSError) as e:
            self.send(400, str(e).encode(), 'text/plain')

    def json(self, data):
        self.send(200, json.dumps(data).encode(), 'application/json')

    def send(self, code, body, ctype, headers=None):
        self.send_response(code)
        self.send_header('Content-Type', ctype)
        self.send_header('Content-Length', str(len(body)))
        for k, v in (headers or {}).items():
            self.send_header(k, v)
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, fmt, *args):  # one line per image would flood the console
        if not str(args[1]).startswith(('2', '3')):
            super().log_message(fmt, *args)


def check():
    rows = query('SELECT name, parentPath, parentPathHash FROM FileSystem_Nodes WHERE mimeType IS NOT NULL')
    mapped = {os.path.normcase(p) for r in rows for s in SIZES if (p := cache_file(*r, s))}
    on_disk = {os.path.normcase(os.path.join(dp, f)) for s in SIZES for dp, _, fs in os.walk(os.path.join(ROOT, s))
               for f in fs}
    orphans = on_disk - mapped
    print(f'{len(rows)} files in database, {len(on_disk)} previews on disk, {len(orphans)} previews not mapped')
    for p in sorted(orphans)[:10]:
        print('  unmapped:', p)
    # A few orphans are normal (Bridge purges rows and files separately); many means the naming rule changed.
    assert len(orphans) <= max(10, len(on_disk) // 100), 'Bridge cache naming rule no longer matches'
    print('OK')


if __name__ == '__main__':
    args = [a for a in sys.argv[1:] if a != '--check']
    ROOT = os.path.realpath(args[0] if args else find_cache())
    if '--check' in sys.argv:
        check()
    else:
        url = 'http://127.0.0.1:8765'
        print(f'Bridge cache: {ROOT}\nViewer: {url}  (Ctrl+C to stop)')
        webbrowser.open(url)
        ThreadingHTTPServer(('127.0.0.1', 8765), Handler).serve_forever()

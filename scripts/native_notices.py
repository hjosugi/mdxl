"""Collect the target's dependency license texts, deduplicated and indexed by crate."""

import hashlib
import json
import re
import subprocess
from pathlib import Path


def cargo(*args):
    return subprocess.check_output(['cargo', *args], encoding='utf-8')


def notices(target, packages):
    tree = cargo('tree', '--locked', '--target', target, '--edges', 'normal', '--prefix', 'none', '--format', '{p}', *packages)
    used = set(re.findall(r'^([^ ]+) v([^ (\n]+)', tree, re.M))
    metadata = json.loads(cargo('metadata', '--format-version', '1', '--locked', '--filter-platform', target))
    texts = {}
    listing = []
    for pkg in sorted(metadata['packages'], key=lambda p: (p['name'], p['version'])):
        if (pkg['name'], pkg['version']) not in used or pkg['name'].startswith('mdxl-'):
            continue
        crate = Path(pkg['manifest_path']).parent
        files = {path for glob in ('LICENSE*', 'LICENCE*', 'COPYING*', 'NOTICE*', 'LICENSES/*') for path in crate.glob(glob) if path.is_file()}
        if pkg['license_file']:
            files.add(crate / pkg['license_file'])
        keys = []
        for path in sorted(files):
            if not path.is_file():
                continue
            data = path.read_bytes()
            if not data or b'\0' in data:
                continue
            digest = hashlib.sha256(data).hexdigest()
            if digest not in texts:
                texts[digest] = (len(texts) + 1, data.decode('utf-8', 'replace'))
            keys.append(str(texts[digest][0]))
        listing.append(f"{pkg['name']} {pkg['version']} | {pkg['license'] or ''} | {pkg['repository'] or ''} | {', '.join(keys)}")
    entries = ['Rust dependencies (crate, version, license, upstream, text identifiers)', *listing]
    for index, contents in texts.values():
        entries.extend(['', f'===== {index} =====', contents])
    return '\n'.join(entries).encode('utf-8')

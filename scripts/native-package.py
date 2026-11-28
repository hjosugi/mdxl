"""Package and launch the Windows or macOS build on its native host."""

import argparse
import os
import plistlib
import shutil
import subprocess
import sys
import tempfile
import time
import tomllib
import zipfile
from pathlib import Path

from native_notices import notices

ROOT = Path(__file__).resolve().parents[1]


def output(*args):
    return subprocess.check_output(args, text=True, encoding="utf-8").strip()


def mac_bundle(stage, binaries, version, tmp):
    contents = stage / 'mdxl.app/Contents'
    resources = contents / 'Resources'
    resources.mkdir(parents=True)
    (contents / 'MacOS').mkdir()
    shutil.copy2(binaries / 'mdxl-app', contents / 'MacOS/mdxl-app')
    iconset = tmp / 'mdxl.iconset'
    iconset.mkdir()
    for size in (16, 32, 128, 256, 512):
        for scale in (1, 2):
            pixels = str(size * scale)
            dest = iconset / f"icon_{size}x{size}{'@2x' if scale == 2 else ''}.png"
            subprocess.run(['sips', '-z', pixels, pixels, ROOT / 'crates/mdxl-app/assets/icon.png', '--out', dest], check=True, stdout=subprocess.DEVNULL)
    subprocess.run(['iconutil', '-c', 'icns', '-o', resources / 'mdxl.icns', iconset], check=True)
    with (contents / 'Info.plist').open('wb') as f:
        plistlib.dump({'CFBundlePackageType': 'APPL', 'CFBundleExecutable': 'mdxl-app',
                       'CFBundleIdentifier': 'io.github.hjosugi.mdxl', 'CFBundleName': 'mdxl',
                       'CFBundleIconFile': 'mdxl.icns', 'CFBundleShortVersionString': version,
                       'CFBundleVersion': version, 'NSHighResolutionCapable': True}, f)
    subprocess.run(['codesign', '--force', '--sign', '-', stage / 'mdxl.app'], check=True)
    subprocess.run(['codesign', '--verify', '--strict', stage / 'mdxl.app'], check=True)


def check_gui(exe, mac):
    proc = subprocess.Popen([str(exe)])
    try:
        if mac:
            subprocess.run(['swift', ROOT / 'scripts/native-window.swift', str(proc.pid)], check=True, timeout=100)
        else:
            import ctypes
            from ctypes import wintypes
            user = ctypes.windll.user32
            callback = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
            seen = []

            @callback
            def inspect(hwnd, unused):
                pid = wintypes.DWORD()
                user.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
                if pid.value == proc.pid and user.IsWindowVisible(hwnd):
                    title = ctypes.create_unicode_buffer(512)
                    user.GetWindowTextW(hwnd, title, len(title))
                    if title.value == 'mdxl':
                        seen.append(title.value)
                return True

            for _ in range(90):
                user.EnumWindows(inspect, 0)
                if seen:
                    break
                if proc.poll() is not None:
                    raise RuntimeError(f'editor exited with status {proc.returncode}')
                time.sleep(0.5)
            if not seen:
                raise RuntimeError('the mdxl editor window did not open')
        print('Native editor window opened.', flush=True)
    finally:
        if proc.poll() is None:
            proc.terminate()
            try:
                proc.wait(8)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait()


def main():
    args = argparse.ArgumentParser(description=__doc__)
    args.add_argument('target', choices=['aarch64-apple-darwin', 'x86_64-apple-darwin', 'x86_64-pc-windows-msvc'])
    target = args.parse_args().target
    host = next(s.removeprefix('host: ') for s in output('rustc', '+stable', '-vV').splitlines() if s.startswith('host: '))
    if host != target:
        raise SystemExit(f'requested {target} but running on {host}')
    with (ROOT / 'Cargo.toml').open('rb') as f:
        version = tomllib.load(f)['workspace']['package']['version']
    mac = sys.platform == 'darwin'
    suffix = '' if mac else '.exe'
    stem = f"mdxl-{version}-{'macos' if mac else 'windows'}-{target.split('-')[0]}"
    out = ROOT / 'dist/native'
    out.mkdir(parents=True, exist_ok=True)
    archive = out / f'{stem}.zip'
    binaries = Path(os.environ.get('CARGO_TARGET_DIR', ROOT / 'target')) / 'release'
    with tempfile.TemporaryDirectory() as temp:
        tmp = Path(temp)
        stage = tmp / stem
        stage.mkdir()
        shutil.copy2(binaries / ('mdxl' + suffix), stage)
        if mac:
            mac_bundle(stage, binaries, version, tmp)
        else:
            shutil.copy2(binaries / 'mdxl-app.exe', stage)
        for name in ('LICENSE', 'README.md', 'examples/order.md', 'docs/FORMAT.md'):
            dest = stage / name
            dest.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(ROOT / name, dest)
        (stage / 'THIRD_PARTY_NOTICES.txt').write_bytes(notices(target, ['-p','mdxl-cli','-p','mdxl-app']))
        extract = tmp / 'expanded'
        extract.mkdir()
        if mac:
            subprocess.run(['ditto', '-c', '-k', '--keepParent', stage, archive], check=True)
            subprocess.run(['ditto', '-x', '-k', archive, extract], check=True)
        else:
            shutil.make_archive(str(archive.with_suffix('')), 'zip', tmp, stem)
            with zipfile.ZipFile(archive) as z:
                z.extractall(extract)
        opened = extract / stem
        cli = opened / ('mdxl' + suffix)
        book = tmp / 'order.xlsx'
        pdf = tmp / 'order.pdf'
        restored = tmp / 'restored.md'
        subprocess.run([cli,'convert',opened/'examples/order.md',book],check=True)
        subprocess.run([cli,'convert',book,pdf],check=True)
        subprocess.run([cli,'convert',pdf,restored],check=True)
        for f in (book, restored):
            if output(cli,'get',f,'集計!B2') != '4200':
                raise RuntimeError(f'wrong formula result in {f}')
        if mac:
            subprocess.run(['codesign','--verify','--strict',opened/'mdxl.app'],check=True)
        check_gui(opened / ('mdxl.app/Contents/MacOS/mdxl-app' if mac else 'mdxl-app.exe'), mac)
        print(f'{archive.name}: native XLSX/PDF round-trip returned 4200')


if __name__ == '__main__':
    main()

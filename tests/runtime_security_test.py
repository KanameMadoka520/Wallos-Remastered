#!/usr/bin/env python3
"""Check an immutable Wallos image and optionally a hardened Compose container.

The filesystem check exports a fresh, never-started container with no user
mounts. No production volumes, environment variables or credentials are read.
"""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import tarfile

ROOT = Path(__file__).resolve().parents[1]
APP = 'var/www/html/'
BIN = '/usr/local/bin/wallos'


def docker(*args):
    return subprocess.check_output(['docker', *args], text=True, timeout=60).strip()


def require(ok, label):
    if not ok:
        raise RuntimeError(label)
    print('PASS', label)


def image_files(image):
    cid = docker('create', '--network=none', image, 'version')
    try:
        files = {}
        owners = {}
        with subprocess.Popen(['docker', 'export', cid], stdout=subprocess.PIPE) as proc:
            with tarfile.open(fileobj=proc.stdout, mode='r|*') as tar:
                for f in tar:
                    key = f.name.removeprefix('./').rstrip('/')
                    if key == 'etc/mtab' and f.issym() and f.linkname == '/proc/mounts':
                        continue
                    if key in ['.dockerenv', 'etc/hosts', 'etc/resolv.conf', 'etc/hostname', 'dev/console']:
                        continue
                    if f.isdir():
                        owners[key] = (f.uid, f.gid, f.mode)
                        continue
                    if not f.isfile() or f.mode & 0o6000 or f.size > 128 << 20:
                        raise RuntimeError('unexpected image entry ' + key)
                    files[key] = hashlib.sha256(tar.extractfile(f).read()).hexdigest()
            if proc.wait(timeout=60) != 0:
                raise RuntimeError('image export failed')
        return files, owners
    finally:
        docker('rm', '-v', cid)


def check_image(image):
    config = json.loads(docker('image', 'inspect', '--format', '{{json .Config}}', image))
    require(config.get('Entrypoint') == [BIN] and config.get('User') == '82:82',
            'single non-root Rust entrypoint')
    require(config.get('Healthcheck', {}).get('Test') == ['CMD', BIN, 'health'], 'native readiness check')
    runtime, dirs = image_files(image)
    require(all(dirs.get(APP + folder) == (82, 82, 0o700) for folder in ('db', 'backups', 'images/uploads/logos')),
            'empty volume roots are private and writable by the application')
    require(dirs['tmp'][2] == 0o1777, 'temporary directory is writable by a non-root process')
    assets = {'robots.txt', 'service-worker.js', 'LICENSE.md'}
    for folder in ['webfonts', 'images', 'scripts', 'styles']:
        for file in (ROOT / folder).rglob('*'):
            name = file.relative_to(ROOT).as_posix()
            if name.startswith('images/uploads/logos/') or file.name.startswith('.'):
                continue
            if file.is_file() and (file.suffix in {'.png', '.ico', '.svg', '.webp', '.css', '.js', '.ttf', '.woff', '.woff2'} or file.name == 'OFL.txt'):
                assets.add(name)
    expected = {APP + name for name in assets} | {BIN[1:], 'etc/ssl/certs/ca-certificates.crt'}
    require(set(runtime) == expected, 'only Rust executable, CA bundle, license and site assets (difference '
            + str(sorted(set(runtime) ^ expected)[:5]) + ')')
    require(all(runtime[APP + name] == hashlib.sha256((ROOT / name).read_bytes()).hexdigest() for name in assets),
            str(len(assets)) + ' packaged site resources match the source byte for byte')


def check_container(container):
    def info(expr):
        return json.loads(docker('container', 'inspect', '--format', '{{json ' + expr + '}}', container))
    require(info('.State.Running') and info('.State.Health.Status') == 'healthy', 'container is ready')
    require(info('.HostConfig.ReadonlyRootfs') and not info('.HostConfig.Privileged'),
            'read-only root, no privileged mode')
    require('ALL' in (info('.HostConfig.CapDrop') or []) and
            any(x.startswith('no-new-privileges') for x in info('.HostConfig.SecurityOpt') or []),
            'all capabilities dropped and privilege escalation disabled')
    require(info('.Config.User').split(':')[0] not in {'', '0', 'root'}, 'runtime user is unprivileged')
    docker('exec', container, BIN, 'health')
    require('integrity and foreign keys OK' in docker('exec', container, BIN, 'verify'),
            'read-only SQLite structure, integrity and foreign keys')
    return info('.Image')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    target = parser.add_mutually_exclusive_group(required=True)
    target.add_argument('--image')
    target.add_argument('--container')
    args = parser.parse_args()
    check_image(check_container(args.container) if args.container else args.image)


if __name__ == '__main__':
    main()

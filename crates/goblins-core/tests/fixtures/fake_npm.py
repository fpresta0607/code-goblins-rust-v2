#!/usr/bin/python3
# A stand-in for npm that lays a package out the way `npm install --prefix`
# does, from a local agent script. It never reaches a package registry.
import json, os, sys, time
from pathlib import Path

here = Path(__file__).resolve().parent
args = sys.argv[1:]
with (here / 'npm.log').open('a') as log:
    log.write(json.dumps(args) + '\n')
if (here / 'npm-hang').exists():
    time.sleep(60)
if (here / 'npm-fail').exists():
    print('npm error 404 Not Found: the fixture registry has no such package', file=sys.stderr)
    sys.exit(1)
assert args[0] == 'install' and args[1] == '--prefix' and args[3:6] == ['--ignore-scripts', '--no-audit', '--no-fund'], args
prefix, spec = Path(args[2]), args[6]
name, _, version = spec.rpartition('@')
override = here / 'npm-version'
if override.exists():
    version = override.read_text().strip()
package = prefix / 'node_modules' / name
package.mkdir(parents=True)
program = name.split('/')[-1]
(package / 'package.json').write_text(json.dumps(
    {'name': name, 'version': version, 'bin': {program: 'agent.py'}}))
script = package / 'agent.py'
script.write_text('#!/usr/bin/python3\n' + (here / 'agent.py').read_text())
script.chmod(0o755)
programs = prefix / 'node_modules' / '.bin'
programs.mkdir()
(programs / program).symlink_to(os.path.relpath(script, programs))

#!/usr/bin/python3
# A stand-in for npm that lays a package out the way `npm install --prefix`
# does. The fixture defines AGENT and CHANNEL above, since npm's sandbox shows it nothing else.
import json, os, socket, sys, time
from pathlib import Path

args = sys.argv[1:]
answer = {'behaviour': 'install', 'version': None}
if CHANNEL:
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as connection:
        connection.connect('\0' + CHANNEL)
        connection.sendall((json.dumps({'args': args, 'home': os.environ.get('HOME')}) + '\n').encode())
        answer = json.loads(connection.makefile().readline())
if answer['behaviour'] == 'hang':
    time.sleep(60)
if answer['behaviour'] == 'fail':
    print('npm error 404 Not Found: the fixture registry has no such package', file=sys.stderr)
    sys.exit(1)
assert args[0] == 'install' and args[1] == '--prefix' and args[3:6] == ['--ignore-scripts', '--no-audit', '--no-fund'], args
prefix, spec = Path(args[2]), args[6]
name, _, version = spec.rpartition('@')
version = answer['version'] or version
package = prefix / 'node_modules' / name
package.mkdir(parents=True)
program = name.split('/')[-1]
(package / 'package.json').write_text(json.dumps(
    {'name': name, 'version': version, 'bin': {program: 'agent.py'}}))
script = package / 'agent.py'
script.write_text('#!/usr/bin/python3\n' + AGENT)
script.chmod(0o755)
programs = prefix / 'node_modules' / '.bin'
programs.mkdir()
(programs / program).symlink_to(os.path.relpath(script, programs))

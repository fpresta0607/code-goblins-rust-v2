#!/usr/bin/python3
# An isolated Herdr protocol peer. It records the terminals it is asked to run
# in runtime.json beside the state directory and never starts a process, so a
# test decides when a terminal has ended.
import json, os, sys
from pathlib import Path

root = Path(os.environ['XDG_STATE_HOME']).parent.parent
runtime = root / 'runtime.json'
methods = ['hello', 'server.status', 'terminal.run', 'terminal.get', 'terminal.list', 'terminal.read',
           'terminal.send', 'terminal.keys', 'terminal.interrupt', 'terminal.kill', 'events.subscribe']
for line in sys.stdin:
    request = json.loads(line)
    params, method = request['params'], request['method']
    state = json.loads(runtime.read_text()) if runtime.exists() else {'terminals': []}
    error = None
    if method == 'hello':
        result = {'generation': 1, 'version': '0.1.23', 'core': {'id': 'agent-core', 'name': 'fixture'},
                  'framed': False, 'methods': methods, 'features': []}
    elif method == 'terminal.run':
        result = {'address': 't' + str(len(state['terminals']) + 1), 'name': params['name'], 'state': 'live',
                  'argv': params['argv'], 'cwd': params['cwd'], 'labels': params['labels'], 'pid': 1000,
                  'exit_code': None, 'reason': None, 'status': {'state': 'idle'}, 'turn': 0, 'reported': True}
        state['terminals'].append(result)
    elif method == 'terminal.list':
        wanted = params.get('labels', {})
        result = {'terminals': [terminal for terminal in state['terminals']
                                if (params.get('all') or terminal['state'] == 'live')
                                and all(terminal['labels'].get(key) == value for key, value in wanted.items())],
                  'hidden_finished': 0, 'machines': []}
    elif method in ('terminal.get', 'terminal.kill'):
        result = next((terminal for terminal in state['terminals'] if terminal['address'] == params['terminal']), None)
        if result is None:
            error = {'code': -32000, 'message': 'no terminal', 'data': {'kind': 'not_found'}}
        elif method == 'terminal.kill':
            result.update(state='finished', pid=None, reason='killed', exit_code=None, status=None)
    else:
        result = None
        error = {'code': -32601, 'message': 'fixture method unavailable', 'data': {'kind': 'not_found'}}
    temporary = root / 'runtime.tmp'
    temporary.write_text(json.dumps(state))
    os.replace(temporary, runtime)
    response = {'jsonrpc': '2.0', 'id': request['id']}
    response['error' if error else 'result'] = error or result
    print(json.dumps(response), flush=True)

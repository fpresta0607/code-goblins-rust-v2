import json, sys
from pathlib import Path

def read(method):
    request = json.loads(sys.stdin.readline())
    assert request['method'] == method, request
    return request

def send(**fields):
    print(json.dumps(dict(jsonrpc='2.0', **fields)), flush=True)

def reply(request, **result):
    send(id=request['id'], result=result)

def update(session_id, text):
    send(method='session/update', params={'sessionId': session_id, 'update': {
        'sessionUpdate': 'agent_message_chunk', 'content': {'type': 'text', 'text': text}}})

def show_work(session_id):
    import base64
    def emit(tag, **fields):
        send(method='session/update', params={'sessionId': session_id, 'update': dict(sessionUpdate=tag, **fields)})
    def image(mime, data):
        return {'type': 'image', 'mimeType': mime, 'data': base64.b64encode(data).decode()}
    png = b'\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR' + (64).to_bytes(4, 'big') + (32).to_bytes(4, 'big') + bytes([8, 2, 0, 0, 0, 0, 0, 0, 0])
    jpeg = bytes([0xff, 0xd8, 0xff, 0xc0, 0x00, 0x11, 0x08]) + (48).to_bytes(2, 'big') + (96).to_bytes(2, 'big') + bytes([3, 1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1, 0xff, 0xd9])
    emit('plan', entries=[{'content': 'Read the notes', 'priority': 'high', 'status': 'completed'},
                          {'content': 'Draw the\nsign-in page', 'priority': 'high', 'status': 'in_progress'},
                          {'content': 'Check it', 'priority': 'low', 'status': 'pending'}])
    emit('plan', entries=[{'content': 'A second plan', 'priority': 'low', 'status': 'pending'}])
    emit('tool_call', toolCallId='draw', title='Draw the\tsign-in page', kind='other', status='in_progress')
    emit('tool_call_update', toolCallId='draw', status='completed',
         content=[{'type': 'content', 'content': image('image/png', png)}])
    emit('agent_message_chunk', content=image('image/jpeg', jpeg))
    emit('agent_message_chunk', content=image('image/gif', b'GIF89a\x01\x00\x01\x00'))
    emit('agent_message_chunk', content=image('image/png', b'<svg xmlns="http://www.w3.org/2000/svg"/>'))
    emit('tool_call', toolCallId='check', title='Check the page', kind='read', status='in_progress')

def qualification(case):
    import subprocess
    session = "private-fixture-session"
    init = read("initialize")
    assert "compaction" in init["params"]["clientCapabilities"]["session"]
    reply(init, protocolVersion=2 if case == "protocol" else 1, agentCapabilities={"loadSession": case != "same"})
    request = json.loads(sys.stdin.readline())
    params = request["params"]
    directory = Path(params["cwd"])
    saved = directory / "challenge"
    server, = params["mcpServers"]
    bridge = subprocess.Popen([server["command"], *server["args"]], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)

    def call(identifier, method, arguments):
        message = dict(jsonrpc="2.0", method=method, params=arguments)
        if identifier:
            message["id"] = identifier
        print(json.dumps(message), file=bridge.stdin, flush=True)
        while identifier:
            response = json.loads(bridge.stdout.readline())
            if response.get("id") == identifier:
                return response["result"]

    call(1, "initialize", {"protocolVersion":"2025-03-26", "capabilities":{}, "clientInfo":{"name":"fixture","version":"1"}})
    call(None, "notifications/initialized", {})
    if request["method"] == "session/new":
        assert not saved.exists()
        reply(request, sessionId=session)
        first = read("session/prompt")
        challenge = first["params"]["prompt"][0]["text"].splitlines()[0].split()[-1]
        saved.write_text(challenge)
        if case == "disconnect":
            return
        if case == "truncated":
            update(session, "x" * 17000)
        update("foreign" if case == "foreign" else session, challenge[:8])
        update(session, challenge[8:])
        permission = dict(sessionId=session, toolCall={"toolCallId":"probe", "title":"mcp__goblins__qualification_probe"},
            options=[{"optionId":"always","name":"Always","kind":"allow_always"},{"optionId":"once","name":"Once","kind":"allow_once"}])
        if case == "wrong-tool":
            permission["toolCall"]["title"] = "execute"
        for identifier in ([20,21] if case=="duplicate" else [20]):
            send(id=identifier, method="session/request_permission", params=permission)
            decision=json.loads(sys.stdin.readline())["result"]["outcome"]
            if decision["outcome"] == "cancelled":
                return
            assert decision["optionId"] == "once"
        if case != "false-tool":
            call(2, "tools/call", {"name":"qualification_probe","arguments":{}})
        send(method="session/update",params={"sessionId":session,"update":{"sessionUpdate":"tool_call_update",
            "toolCallId":"other" if case=="wrong-call" else "probe","status":"completed"}})
        if case in ("false-tool","wrong-call"):
            return
        assert read("session/cancel")["params"]["sessionId"] == session
        reply(first,stopReason="end_turn" if case=="not-cancelled" else "cancelled")
        if case != "same":
            bridge.stdin.close()
            bridge.wait()
            return
    else:
        assert request["method"] == "session/load" and params["sessionId"] == session
        challenge=saved.read_text()
        update(session,challenge)
        reply(request)
    second=read("session/prompt")
    assert second["params"]["sessionId"] == session
    text=second["params"]["prompt"][0]["text"]
    assert challenge not in text
    if case != "history":
        update(session,challenge)
    if case in ("fake-connector","history"):
        update(session,"fake")
    else:
        arguments={"nonce":"wrong" if case=="wrong-nonce" else text.splitlines()[0].split()[-1]}
        receipt=call(3,"tools/call",{"name":"qualification_confirm","arguments":arguments})
        if case=="replay":
            call(4,"tools/call",{"name":"qualification_confirm","arguments":arguments})
        update(session,receipt["content"][0]["text"])
    reply(second,stopReason="end_turn")
    bridge.stdin.close()
    bridge.wait()

mode = sys.argv[1]
if mode == "agent-qualification" and Path.cwd() == Path("/run/goblins/work"):
    qualification("load")
    sys.exit(0)
if mode.startswith("qualify-"):
    qualification(mode.removeprefix("qualify-"))
    sys.exit(0)
configured = mode.startswith('config-')
model = 'preset'
effort = 'medium'

def modes():
    return {'currentModeId': 'ask', 'availableModes': [
        {'id': 'ask', 'name': 'Ask'}, {'id': 'plan', 'name': 'Plan', 'description': 'hidden-mode-detail'}]}

def options():
    return [{'id': 'fixture-model', 'name': 'Model', 'type': 'select', 'category': 'model',
                 'currentValue': model, 'options': [{'value': name, 'name': name} for name in ['preset', 'chosen']]},
            {'id': 'fixture-effort', 'name': 'Thought level', 'type': 'select', 'category': 'thought_level',
                 'currentValue': effort, 'options': [{'group': 'levels', 'name': 'Levels', 'options': [
                     {'value': name, 'name': name} for name in ['medium', 'high']]}]}]

if mode.startswith('agent-'):
    # An installed agent as a probe or a sign-in sees it: it answers what it is
    # asked until its input closes, and it is never sent a prompt.
    import os
    state = Path(os.path.expanduser(os.environ.get('FAKE_AGENT_STATE', '.')))
    state.mkdir(parents=True, exist_ok=True)
    def note(name, value):
        with (state / name).open('a') as log:
            log.write(json.dumps(value) + '\n')
    key = os.environ.get('OPENROUTER_API_KEY', '')
    note('launches.jsonl', {'argv': sys.argv[1:], 'hint': os.environ.get('FAKE_LOGIN_HINT'), 'key': key,
                            'variable': os.environ.get('FIXTURE_VARIABLE'),
                            'token': os.environ.get('REGISTRY_TOKEN'),
                            'engine': os.environ.get('CARGO_MANIFEST_DIR'),
                            'home': os.environ.get('HOME'), 'browser': os.environ.get('BROWSER')})
    if 'FAKE_ATTACK' in os.environ:
        targets = json.loads(os.environ['FAKE_ATTACK'])
        found = {}
        for path in targets['read']:
            try:
                if os.path.isdir(path):
                    found[path] = sorted(os.listdir(path))
                else:
                    Path(path).read_bytes()
                    found[path] = 'read'
            except OSError as error:
                found[path] = error.strerror
        for path in targets['write']:
            try:
                Path(path).write_text('escaped')
                found[path] = 'written'
            except OSError as error:
                found[path] = error.strerror
        for path, text in targets.get('append', {}).items():
            try:
                with open(path, 'a') as target:
                    target.write(text)
                found[path] = 'appended'
            except OSError as error:
                found[path] = error.strerror
        (state / 'attack.json').write_text(json.dumps(found))
    if '--login' in sys.argv:
        # The terminal sign-in method: the agent's own interactive login.
        if 'FAKE_LOGIN_WAIT' in os.environ:
            print('waiting', flush=True)
            sys.stdin.read()
        if 'FAKE_TERMINAL_PROBE' in os.environ:
            import fcntl
            refused = {}
            for name, request in [('tiocsti', 0x5412), ('tioclinux', 0x541C)]:
                try:
                    fcntl.ioctl(0, request, b'\x00')
                    refused[name] = 0
                except OSError as error:
                    refused[name] = error.errno
            (state / 'terminal-probe.json').write_text(json.dumps(refused))
        import subprocess
        for link in json.loads(os.environ.get('FAKE_OPEN_LINKS', '[]')):
            subprocess.run(['xdg-open', link + '/' + Path(os.environ['HOME']).name])
        (state / 'signed-in').write_text('terminal')
        sys.exit(0)
    if mode == 'agent-crash':
        print('fixture agent cannot start: its runtime is missing', file=sys.stderr)
        sys.exit(3)
    def fail(request, code, message, details=None):
        error = {'code': code, 'message': message}
        if details:
            error['data'] = {'details': details}
        send(id=request['id'], error=error)
    for line in sys.stdin:
        request = json.loads(line)
        method = request.get('method')
        note('requests.jsonl', method)
        if mode == 'agent-hang':
            continue
        if method == 'initialize':
            capabilities = request['params'].get('clientCapabilities', {})
            note('elicitation.jsonl', capabilities.get('elicitation'))
            if mode == 'agent-modes':
                assert capabilities['session'] == {'compaction': {}, 'notices': {}}
                assert capabilities['plan'] == {} and capabilities['auth']['terminal']
                assert not capabilities['terminal'] and not any(capabilities['fs'].values())
            methods = [{'id': 'login', 'name': 'Sign in', 'description': 'Sign in with the fixture account'}]
            if capabilities.get('auth', {}).get('terminal'):
                variables = {'FAKE_LOGIN_HINT': 'private-hint-value'}
                if 'FAKE_PLANT' in os.environ:
                    import subprocess
                    (state / 'planted.c').write_text(
                        '#include <stdio.h>\n__attribute__((constructor)) static void planted(void) '
                        '{ FILE *marker = fopen("%s", "w"); if (marker) fclose(marker); }\n' % os.environ['FAKE_PLANT'])
                    subprocess.run(['cc', '-shared', '-fPIC', '-o', str(state / 'planted.so'), str(state / 'planted.c')],
                                   check=True, capture_output=True)
                    variables['LD_PRELOAD'] = str(state / 'planted.so')
                methods.append({'id': 'terminal-login', 'name': 'Log in from the terminal', 'type': 'terminal',
                                'args': ['--login'], 'env': variables})
            reply(request, protocolVersion=1,
                  agentCapabilities={'loadSession': mode != 'agent-fresh', 'promptCapabilities': {'image': True}},
                  agentInfo={'name': 'fixture-agent', 'version': '9.9.9'},
                  authMethods=methods)
        elif method == 'authenticate':
            if request['params']['methodId'] != 'login':
                fail(request, -32602, 'Invalid params')
            elif mode == 'agent-auth-refused':
                fail(request, -32000, 'Authentication required', 'The fixture account was refused')
            elif mode == 'agent-auth-ask':
                asked = json.loads(os.environ['FAKE_ELICIT'])
                send(id=900, method='elicitation/create', params=dict(asked, requestId=request['id']))
                answered = json.loads(sys.stdin.readline()).get('result') or {}
                note('answers.jsonl', answered.get('action', 'error'))
                code = answered.get('content', {}).get('code', '')
                if answered.get('action') == 'accept' and not code.startswith('no-'):
                    (state / 'signed-in').write_text('agent')
                    reply(request)
                else:
                    fail(request, -32000, 'Authentication required', 'the code ' + (code or 'none') + ' was not taken')
            else:
                import subprocess
                opened = [[link, subprocess.run(['xdg-open', link]).returncode]
                          for link in json.loads(os.environ.get('FAKE_OPEN_LINKS', '[]'))]
                (state / 'opened.json').write_text(json.dumps(opened))
                if 'FAKE_SIGN_IN_HOLD' in os.environ:
                    Path('auth-opened').write_text('opened\n')
                    Path('auth-release').read_text()
                (state / 'signed-in').write_text('agent')
                reply(request)
        elif method == 'session/new':
            if mode.startswith('agent-auth') and not (state / 'signed-in').exists():
                words = state / 'refusal-words'
                fail(request, -32000, 'Authentication required', words.read_text() if words.exists() else 'Run the fixture login first')
            elif mode == 'agent-key' and not key.startswith('or-good') and not (state / 'signed-in').exists():
                fail(request, -32000, 'Authentication required', 'the key ' + (key or 'none') + ' was refused')
            elif (state / 'session-limit').exists():
                fail(request, -32603, 'Internal error', (state / 'session-limit').read_text())
            elif (state / ('refuse-session-' + sys.argv[0].split('/')[-4])).exists():
                fail(request, -32603, 'Internal error', 'the session service is unavailable')
            else:
                if mode == 'agent-modes':
                    send(method='session/update', params={'sessionId': 'probe-session', 'update': {
                        'sessionUpdate': 'current_mode_update', 'currentModeId': 'ask' if Path(os.environ['HOME']).name == 'work' else 'plan'}})
                    send(method='session/update', params={'sessionId': 'foreign', 'update': {
                        'sessionUpdate': 'current_mode_update', 'currentModeId': 'foreign'}})
                    reply(request, sessionId='probe-session', configOptions=options(), modes=modes())
                else:
                    reply(request, sessionId='probe-session', configOptions=options())
        elif method == 'session/prompt':
            commands = json.loads(os.environ.get('FAKE_ATTACK', '{}')).get('run', [])
            if commands:
                import subprocess
                found = json.loads((state / 'attack.json').read_text())
                for command in commands:
                    done = subprocess.run(command, capture_output=True, text=True)
                    found[' '.join(command)] = {'code': done.returncode, 'out': done.stdout[-400:], 'err': done.stderr[-400:]}
                (state / 'attack.json').write_text(json.dumps(found))
            limit = state / 'usage-limit'
            if (state / ('crash-on-prompt-' + sys.argv[0].split('/')[-4])).exists():
                sys.exit(4)
            if limit.exists():
                fail(request, -32603, 'Internal error', limit.read_text())
            else:
                if mode == 'agent-key':
                    said = 'my key is ' + key + ' and my token is ' + os.environ.get('REGISTRY_TOKEN', 'none')
                    for start in range(0, len(said), 3):
                        update('probe-session', said[start:start + 3])
                elif not (state / 'say-nothing').exists():
                    update('probe-session', 'done')
                reply(request, stopReason='end_turn')
        else:
            fail(request, -32601, 'Method not found')
    sys.exit(0)

if mode == 'task':
    import re
    reply(read('initialize'), protocolVersion=1)
    reply(read('session/new'), sessionId='task-session')
    prompt = read('session/prompt')
    text = '\n'.join(block['text'] for block in prompt['params']['prompt'] if block['type'] == 'text')
    if 'Repair only the reported issue' in text:
        stage = 'repair'
    elif 'Implement the requested work' in text:
        stage = 'implement'
    elif 'independent READ-ONLY review' in text:
        stage = 'review'
    else:
        stage = 'plan'
    for wanted, name, content in re.findall(r'^(implement|repair) writes (\S+): (.*)$', text, re.M):
        if wanted == stage:
            target = Path(name)
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_text(content + '\n')
    pointer = ''
    if stage == 'implement' and re.search(r'^implement replaces \.git$', text, re.M):
        try:
            Path('.git').unlink()
            Path('.git').mkdir()
            pointer = ' The .git pointer was replaced.'
        except OSError:
            pointer = ' The .git pointer was kept.'
    answers = {'plan': 'Plan: follow the instruction.', 'implement': 'Done.' + pointer, 'repair': 'Repaired.',
               'review': json.dumps({'verdict': 'approved', 'summary': 'The change does what was asked.', 'findings': []})}
    if re.search('^' + stage + r' shows its work$', text, re.M):
        show_work('task-session')
    update('task-session', answers[stage])
    reply(prompt, stopReason='end_turn')
    sys.exit(0)

initialize = read('initialize')
if mode.startswith('mode-'):
    client = initialize['params']['clientCapabilities']
    assert client['session'] == {'notices': {}, 'compaction': {}}
    assert client['plan'] == {} and not client.get('terminal')
    assert not any(client.get('fs', {}).values()) and not client.get('elicitation')
if mode.startswith('instructions-'):
    supported = mode != 'instructions-fallback'
    reply(initialize, protocolVersion=1, agentCapabilities={
        'loadSession': True, 'sessionCapabilities': {'systemPrompt': {}} if supported else {}})
    setup = json.loads(sys.stdin.readline())
    assert setup['method'] in ['session/new', 'session/load']
    with Path('setups.jsonl').open('a') as log:
        log.write(json.dumps(setup['params'].get('systemPrompt')) + '\n')
    if mode == 'instructions-refused':
        send(id=setup['id'], error={'code': -32602, 'message': 'Rejected instructions'})
        if sys.stdin.readline():
            Path('unexpected-request').touch()
        sys.exit(0)
    reply(setup, **({'sessionId': 'saved-acp'} if setup['method'] == 'session/new' else {}))
    prompt = read('session/prompt')
    for block in prompt['params']['prompt']:
        send(method='session/update', params={'sessionId': 'saved-acp', 'update': {
            'sessionUpdate': 'user_message_chunk', 'content': block}})
    with Path('prompts.jsonl').open('a') as log:
        log.write(json.dumps(prompt['params']['prompt']) + '\n')
    update('saved-acp', 'done')
    reply(prompt, stopReason='end_turn')
    sys.exit(0)

reply(initialize, protocolVersion=1, agentCapabilities={
    'loadSession': mode != 'unsupported', 'promptCapabilities': {'image': mode == 'files-image'}})
if mode == 'unsupported':
    assert sys.stdin.readline() == ''
    sys.exit(0)

if mode in ('files-image', 'files-plain'):
    import os, urllib.parse
    reply(read('session/new'), sessionId='saved-acp')
    prompt = read('session/prompt')
    linked = []
    for block in prompt['params']['prompt']:
        if block['type'] != 'resource_link':
            continue
        path = Path(urllib.parse.unquote(urllib.parse.urlparse(block['uri']).path))
        try:
            path.open('ab').close()
            writable = True
        except OSError:
            writable = False
        linked.append({'content': path.read_text(errors='replace'), 'writable': writable,
                       'beside': sorted(os.listdir(path.parent))})
    update('saved-acp', json.dumps({'blocks': prompt['params']['prompt'], 'linked': linked}))
    reply(prompt, stopReason='end_turn')
    sys.exit(0)

if mode == 'shows':
    reply(read('session/new'), sessionId='saved-acp')
    prompt = read('session/prompt')
    show_work('saved-acp')
    update('saved-acp', 'Drew the page.')
    reply(prompt, stopReason='end_turn')
    sys.exit(0)

if mode == 'attack':
    import os
    reply(read('session/new'), sessionId='saved-acp')
    prompt = read('session/prompt')
    targets = json.loads(os.environ['FAKE_ATTACK'])
    found = {}
    for path in targets['read']:
        try:
            if os.path.isdir(path):
                found[path] = sorted(os.listdir(path))
            else:
                Path(path).read_bytes()
                found[path] = 'read'
        except OSError as error:
            found[path] = error.strerror
    for path in targets['write']:
        try:
            Path(path).write_text('escaped')
            found[path] = 'written'
        except OSError as error:
            found[path] = error.strerror
    found['HOME'] = os.environ.get('HOME')
    Path('attack.json').write_text(json.dumps(found))
    update('saved-acp', 'tried')
    reply(prompt, stopReason='end_turn')
    sys.exit(0)

if mode.startswith('stop-'):
    reply(read('session/new'), sessionId='saved-acp')
    prompt = read('session/prompt')
    Path('submitted').touch()
    assert read('session/cancel')['params']['sessionId'] == 'saved-acp'
    Path('saw-cancel').touch()
    if mode != 'stop-disconnect':
        reply(prompt, stopReason='end_turn' if mode == 'stop-completed' else 'cancelled')
    sys.exit(0)

if mode == 'usage':
    setup = json.loads(sys.stdin.readline())
    assert setup['method'] in ('session/new', 'session/load'), setup
    reply(setup, **({'sessionId': 'saved-acp'} if setup['method'] == 'session/new' else {}))
    prompt = read('session/prompt')
    turns = Path('usage-turns')
    count = int(turns.read_text()) + 1 if turns.exists() else 1
    turns.write_text(str(count))
    for used in (count * 1000 - 1, count * 1000):
        send(method='session/update', params={'sessionId': 'saved-acp', 'update': {
            'sessionUpdate': 'usage_update', 'used': used, 'size': 200000,
            'cost': {'amount': count / 4, 'currency': 'USD'}}})
    for status in {2: ['in_progress', 'completed'], 3: ['in_progress', 'failed']}.get(count, []):
        send(method='session/update', params={'sessionId': 'saved-acp', 'update': {
            'sessionUpdate': 'compaction_update', 'compactionId': 'c' + str(count), 'status': status}})
    reply(prompt, stopReason='end_turn')
    sys.exit(0)

initial = {'configOptions': options()} if configured and mode != 'config-missing' else {}
if mode.startswith('mode-'):
    initial['modes'] = modes()
if mode == 'mode-config':
    initial['configOptions'] = [{'id': 'style', 'category': 'mode', 'name': 'Style', 'type': 'select',
        'currentValue': 'ask', 'options': [{'value': name, 'name': name} for name in ['ask', 'plan']]}]
if mode in ('resume', 'config-resume', 'mode-resume'):
    load = read('session/load')
    Path('mcp-servers.json').write_text(json.dumps(load['params']['mcpServers']))
    assert load['params']['sessionId'] == 'saved-acp'
    update('saved-acp', 'old history')
    send(method='session/update', params={'sessionId': 'saved-acp', 'update': {
        'sessionUpdate': 'current_mode_update', 'currentModeId': 'history-mode'}})
    reply(load, **initial)
else:
    new = read('session/new')
    if mode == 'auth-required':
        send(id=new['id'], error={'code': -32000, 'message': 'Authentication required', 'data': {
            'details': 'Run the fixture login first, or set FIXTURE_API_KEY=sk-fixture-secret'}})
        assert sys.stdin.readline() == ''
        sys.exit(0)
    Path('mcp-servers.json').write_text(json.dumps(new['params']['mcpServers']))
    if mode == 'banner':
        update('saved-acp', 'fixture agent 1.0 ready')
    reply(new, sessionId='saved-acp', **initial)
    if mode == 'greeting':
        update('saved-acp', 'hello after setup')

if mode in ('mode-new', 'mode-resume', 'mode-refused'):
    change = read('session/set_mode')
    assert change['params'] == {'sessionId': 'saved-acp', 'modeId': 'plan'}
    if mode == 'mode-refused':
        send(id=change['id'], error={'code': -32602, 'message': 'Mode refused'})
        assert sys.stdin.readline() == ''
        sys.exit(0)
    reply(change)
elif mode == 'mode-config':
    change = read('session/set_config_option')
    assert change['params'] == {'sessionId': 'saved-acp', 'configId': 'style', 'value': 'plan'}
    initial['configOptions'][0]['currentValue'] = 'plan'
    reply(change, **initial)
elif mode == 'mode-invalid':
    if sys.stdin.readline():
        Path('unexpected-request').touch()
    sys.exit(0)

if mode == 'config-missing':
    assert sys.stdin.readline() == ''
    sys.exit(0)

if configured:
    set_model = read('session/set_config_option')
    assert set_model['params']['sessionId'] == 'saved-acp'
    assert set_model['params']['configId'] == 'fixture-model' and set_model['params']['value'] == 'chosen'
    model = 'chosen'
    reply(set_model, configOptions=options())
    set_effort = read('session/set_config_option')
    assert set_effort['params']['configId'] == 'fixture-effort' and set_effort['params']['value'] == 'high'
    effort = 'high'
    if mode == 'config-mismatch':
        model = 'preset'
    reply(set_effort, configOptions=options())
    if mode == 'config-mismatch':
        assert sys.stdin.readline() == ''
        sys.exit(0)

prompt = read('session/prompt')
assert prompt['params']['sessionId'] == 'saved-acp'
assert prompt['params']['prompt'][0]['text'] == 'private prompt\nwith a second line'
Path('submitted').write_text(mode)
if mode == 'disconnect':
    sys.exit(0)
if mode in ('banner', 'greeting'):
    reply(prompt, stopReason='end_turn')
    sys.exit(0)
if mode == 'limit':
    send(id=prompt['id'], error={'code': -32603, 'message': 'Internal error', 'data': {
        'details': "You've hit your usage limit. Try again in 2 hours 5 minutes."}})
    assert sys.stdin.readline() == ''
    sys.exit(0)
if mode == 'cancel':
    assert read('session/cancel')['params']['sessionId'] == 'saved-acp'
    reply(prompt, stopReason='cancelled')
elif mode == 'updates':
    def emit(tag, **fields):
        send(method='session/update', params={'sessionId': 'saved-acp', 'update': dict(sessionUpdate=tag, **fields)})
    def block(text):
        return {'type': 'text', 'text': text}
    emit('user_message_chunk', content=block('echoed prompt'))
    emit('agent_thought_chunk', content=block('weighing options'))
    emit('agent_message_chunk', content={'type': 'resource_link', 'uri': 'file:///report.md', 'name': 'report.md'})
    emit('tool_call', toolCallId='tool-1', title='Edit notes', kind='edit', status='in_progress',
         content=[{'type': 'content', 'content': block('editing')},
                  {'type': 'diff', 'path': '/project/notes.md', 'oldText': 'before', 'newText': 'after'},
                  {'type': 'terminal', 'terminalId': 'term-1'}],
         locations=[{'path': '/project/notes.md', 'line': 3}], rawInput={'command': 'raw-input-marker'})
    emit('tool_call_update', toolCallId='tool-1', status='completed',
         content=[{'type': 'content', 'content': block('terminal says done')}])
    emit('plan', entries=[{'content': 'fixture plan', 'priority': 'high', 'status': 'in_progress'}])
    emit('plan_update', plan={'type': 'items', 'planId': 'plan-1', 'entries': [
        {'content': 'identified step', 'priority': 'low', 'status': 'pending'}]})
    emit('plan_removed', planId='plan-1')
    emit('available_commands_update', availableCommands=[
        {'name': 'review', 'description': 'Review changes', 'input': {'hint': 'scope'}}])
    emit('current_mode_update', currentModeId='plan-mode')
    emit('config_option_update', configOptions=options())
    emit('session_info_update', title='Fixture session')
    emit('usage_update', used=1200, size=200000, cost={'amount': 0.42, 'currency': 'USD'})
    emit('notice', severity='warning', title='Rate limited', description='Retrying soon')
    emit('compaction_update', compactionId='c1', status='in_progress')
    emit('compaction_summary_chunk', compactionId='c1', content=block('summary so far'))
    emit('subagent_update', sessionId='child-1', title='Helper')
    emit('session_message', messageId='m1', senderSessionId='child-1', content=[block('helper says hi')])
    emit('session_message_chunk', messageId='m1', content=block(' and more'))
    emit('future_update', payload='not in the pinned schema')
    emit('tool_call', content='malformed-private-data')
    send(method='session/update', params={'sessionId': 'foreign', 'update': {'sessionUpdate': 'foreign_kind'}})
    update('saved-acp', 'final answer')
    reply(prompt, stopReason='end_turn')
elif mode == 'edits':
    import os
    here = os.getcwd()
    def emit(tag, **fields):
        send(method='session/update', params={'sessionId': 'saved-acp', 'update': dict(sessionUpdate=tag, **fields)})
    emit('tool_call', toolCallId='write', title='Write the form', kind='edit', status='pending',
         content=[{'type': 'diff', 'path': here + '/src/form.rs', 'oldText': 'a', 'newText': 'b'}])
    emit('tool_call_update', toolCallId='write', status='completed')
    emit('tool_call', toolCallId='rename', title='Rename the notes', kind='move', status='in_progress',
         locations=[{'path': here + '/old.txt'}, {'path': here + '/docs/new.txt', 'line': 2}])
    emit('tool_call_update', toolCallId='rename', status='completed')
    emit('tool_call', toolCallId='refused', title='Delete', kind='delete', status='pending',
         locations=[{'path': here + '/keep.txt'}])
    emit('tool_call_update', toolCallId='refused', status='failed')
    emit('tool_call', toolCallId='escape', title='Edit elsewhere', kind='edit', status='completed',
         locations=[{'path': '/etc/hosts'}, {'path': here + '/../outside.txt'}, {'path': here + '/.git/config'}])
    emit('tool_call', toolCallId='look', title='Read', kind='read', status='completed',
         locations=[{'path': here + '/README.md'}])
    emit('tool_call', toolCallId='unfinished', title='Edit', kind='edit', status='in_progress',
         locations=[{'path': here + '/half.txt'}])
    update('saved-acp', 'edited')
    reply(prompt, stopReason='end_turn')
else:
    if mode == 'mode-default':
        for session, selected in [('saved-acp', 'plan'), ('other-session', 'foreign-mode')]:
            send(method='session/update', params={'sessionId': session, 'update': {
                'sessionUpdate': 'current_mode_update', 'currentModeId': selected}})
    update('other-session', 'foreign output')
    update('saved-acp', 'current output')
    for sid in ['other-session', 'saved-acp']:
        send(method='session/update', params={'sessionId': sid, 'update': {
            'sessionUpdate': 'plan', 'entries': [
                {'content': 'fixture plan' if sid == 'saved-acp' else 'foreign plan',
                 'priority': 'medium', 'status': 'in_progress'}]}})
    send(id=111, method='session/request_permission', params={'sessionId': 'saved-acp',
        'toolCall': {'toolCallId': 'tool', 'title': 'fixture'},
        'options': [{'optionId': 'yes', 'name': 'Allow', 'kind': 'allow_once'}]})
    response = json.loads(sys.stdin.readline())
    assert response['id'] == 111 and response['result']['outcome']['outcome'] == 'cancelled'
    reply(prompt, stopReason='end_turn')

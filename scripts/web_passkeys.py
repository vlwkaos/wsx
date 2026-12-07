"""Settings > Secrets through a served site, for scripts/test-web-client.py (docs/secrets.md
"Proof"): the capability bits, the passkey gate on each reveal and Save with a software ES256
authenticator (scripts/webauthn-fixture.mjs), and no value in the server's log or state. With
--browser, the page itself (scripts/web-passkeys.mjs) with Chrome's virtual authenticator.
A WebAuthn rpId is a domain, so these sites are on `localhost`, not 127.0.0.1."""
import hashlib
import json
import subprocess
import sys
from pathlib import Path
from types import SimpleNamespace

HERE = Path(__file__).resolve().parent
PASSWORD = 'wsx-test'
GLOBAL = 'ghp_webglobal_Q1w2E3r4T5y6U7'
OWN = 'pk_project_Z9x8C7v6B5n4M3'
NEW = 'nt_new_value_A1s2D3f4G5h6'


def keychain(work):
    """A throwaway keychain for this run's wsxd; nothing on Linux, which has no `security`."""
    if sys.platform != 'darwin':
        return {}
    path = work / 'secrets.keychain-db'
    for args in (['create-keychain', '-p', PASSWORD], ['unlock-keychain', '-p', PASSWORD], ['set-keychain-settings']):
        subprocess.run(['/usr/bin/security'] + args + [str(path)], check=True, timeout=20, capture_output=True,
                       env={'HOME': str(work / 'home'), 'PATH': '/usr/bin:/bin'})
    return {'WSX_SECRET_KEYCHAIN': str(path)}


def save_digest(list_id, changes, sessions=None):
    """crates/wsx-core/src/secret/mod.rs `save_digest`: what a Save's challenge confirms."""
    digest = hashlib.sha256(list_id.encode())
    for change in changes:
        digest.update(b'\0' + change['name'].encode())
        digest.update(b'\0remove' if change.get('remove') else hashlib.sha256(change['value'].encode()).digest())
    digest.update(b'\0-' if sessions is None else b'\0on' if sessions else b'\0off')
    return digest.hexdigest()


def journey(**parts):
    """`parts`: the journey's own helpers and folders (scripts/test-web-client.py `web_journey`)."""
    if sys.platform != 'darwin':
        return
    c = SimpleNamespace(**parts)
    ports = {name: c.free_port() for name in ('keys', 'plain', 'writer')}
    files = {}
    for name, capabilities in (('keys', '"secrets_read", "secrets_write"'), ('plain', '"chat_send"'), ('writer', '"secrets_write"')):
        files[name] = c.site_file(name, (
            'id = "%s"\nname = "%s"\nport = %d\npublic_origin = "http://localhost:%d"\npanels = ["chat"]\ntheme = "default"\n'
            '[access]\nprojects = "all"\ncapabilities = [%s]\n[secrets]\nhide_after = 30\n') % (name, name, ports[name], ports[name], capabilities))
    sites = {}
    for name in files:
        c.processes.append(c.start([str(c.wsx), 'web', 'serve', '--site', str(files[name])], env=c.env, cwd=c.work,
                                   stdout=subprocess.DEVNULL, stderr=(c.work / (name + '.log')).open('a')))
        sites[name] = c.Site(ports[name], '', 'http://localhost:%d' % ports[name])
        c.wait(lambda: _up(sites[name]), name + ' site', 20)
    keys, plain, writer = sites['keys'], sites['plain'], sites['writer']
    for name, site in sites.items():
        code = c.cli('web', 'pair', '--site', files[name]).stdout.splitlines()[0].rsplit(' ', 1)[1]
        status, headers, body = site.request('POST', '/api/pair', {'code': code.lower(), 'name': name + ' phone'}, raw=True)
        assert status == 200, body
        site.cookie = headers['set-cookie'].split(';')[0]

    def wsx_in(text, *arguments):
        done = subprocess.run([str(c.wsx), *arguments], input=text, env=c.env, cwd=c.work, capture_output=True, text=True, timeout=20)
        assert done.returncode == 0, (arguments, done.stdout, done.stderr)
        return done.stdout

    wsx_in(GLOBAL, 'secret', 'set', 'GITHUB_TOKEN', '--global')
    wsx_in('PROJECT_KEY=%s\n' % OWN, 'secret', 'set', '-p', 'project')
    assert plain.request('GET', '/api/secrets')[0] == 403
    status, listed = keys.request('GET', '/api/secrets')
    assert status == 200 and not listed['passkey'], listed
    project = next(known['id'] for known in listed['projects'] if known['name'] == 'project')
    assert [entry['list'] for entry in listed['lists']] == ['global', project], listed
    assert GLOBAL not in json.dumps(listed) and OWN not in json.dumps(listed)
    c.ok('secrets: a site without secrets_read gets 403; one with it lists names only')

    reveal = {'kind': 'reveal', 'list': 'global', 'name': 'GITHUB_TOKEN'}
    status, body = keys.request('POST', '/api/secrets/challenge', {'purpose': reveal})
    assert status == 401 and body['error']['code'] == 'confirm_required', body
    status, body = keys.request('POST', '/api/secrets/reveal', {'list': 'global', 'name': 'GITHUB_TOKEN'})
    assert status == 401 and body['error']['code'] == 'confirm_required', body
    # ^ The passkey: a code from wsxd, then the authenticator's registration over it.
    code = c.cli('web', 'pair', '--site', files['keys'], '--passkey').stdout.splitlines()[0].rsplit(' ', 1)[1]
    origin, keyfile = 'http://localhost:%d' % ports['keys'], c.work / 'passkey.json'

    def fixture(*arguments):
        done = subprocess.run([c.node, str(HERE / 'webauthn-fixture.mjs'), *map(str, arguments)],
                              capture_output=True, text=True, timeout=20)
        assert done.returncode == 0, done.stderr
        return json.loads(done.stdout)

    registration = fixture('register', keyfile, origin, code)
    assert plain.request('POST', '/api/secrets/passkey', {'code': code, 'registration': registration})[0] == 403
    status, body = keys.request('POST', '/api/secrets/passkey', {'code': code, 'registration': registration})
    assert status == 200, body
    status, body = keys.request('POST', '/api/secrets/passkey', {'code': code, 'registration': registration})
    assert status == 401, 'a passkey code is used once: %s' % body
    assert keys.request('GET', '/api/secrets')[1]['passkey']

    def assertion(purpose, forge=False, list_id=None):
        status, body = keys.request('POST', '/api/secrets/challenge', {'purpose': purpose, 'list': list_id})
        assert status == 200, body
        return fixture('assert', keyfile, origin, body['challenge'], *(['forge'] if forge else []))

    signed = assertion(reveal)
    status, headers, body = keys.request('POST', '/api/secrets/reveal', {'list': 'global', 'name': 'GITHUB_TOKEN', 'assertion': signed}, raw=True)
    assert status == 200 and json.loads(body)['value'] == GLOBAL, body
    assert headers.get('cache-control') == 'no-store', headers
    status, body = keys.request('POST', '/api/secrets/reveal', {'list': 'global', 'name': 'GITHUB_TOKEN', 'assertion': signed})
    assert status == 401 and body['error']['code'] == 'confirm_failed', 'a reused challenge: %s' % body
    status, body = keys.request('POST', '/api/secrets/reveal', {'list': 'global', 'name': 'GITHUB_TOKEN', 'assertion': assertion(reveal, forge=True)})
    assert status == 401 and body['error']['code'] == 'confirm_failed', 'a forged assertion: %s' % body
    assert writer.request('GET', '/api/secrets')[0] == 200
    assert writer.request('POST', '/api/secrets/challenge', {'purpose': reveal})[0] == 403, 'secrets_write alone shows no value'
    c.ok('secrets: a reveal answers 401 without an assertion, for a reused challenge and a forged one, and 200 no-store with one; '
         'secrets_write alone reveals nothing')

    good = [{'name': 'NEW_TOKEN', 'value': NEW}, {'name': 'GITHUB_TOKEN', 'value': OWN + '_gh'}]
    bad = good + [{'name': 'bad name', 'value': 'whatever-value'}]
    assert plain.request('POST', '/api/secrets', {'list': project, 'changes': good})[0] == 403
    status, body = keys.request('POST', '/api/secrets', {'list': project, 'changes': good})
    assert status == 401 and body['error']['code'] == 'confirm_required', body
    status, body = keys.request('POST', '/api/secrets', {'list': project, 'changes': bad, 'assertion': assertion(
        {'kind': 'save', 'digest': save_digest(project, bad)}, list_id=project)})
    assert status == 400, body
    assert 'NEW_TOKEN' not in c.cli('secret', 'list').stdout, 'a Save with one bad change stored some'
    purpose = {'kind': 'save', 'digest': save_digest(project, good)}
    status, body = keys.request('POST', '/api/secrets', {'list': project, 'changes': good, 'assertion': assertion(purpose, list_id=project)})
    assert status == 200 and [entry['name'] for entry in body['saved']] == ['NEW_TOKEN', 'GITHUB_TOKEN'], body
    assert NEW not in json.dumps(body) and OWN not in json.dumps(body)
    log = c.cli('secret', 'list', '--log').stdout
    for line in ('Show GITHUB_TOKEN global web:keys phone', 'Set NEW_TOKEN %s web:keys phone' % project,
                 'Set GITHUB_TOKEN %s web:keys phone' % project):
        assert line in log, log
    for value in (GLOBAL, OWN, NEW):
        assert value not in log, log
        for stored in [c.work / 'keys.log'] + [path for path in (c.work / 'state/wsx/web').rglob('*') if path.is_file()]:
            assert value.encode() not in stored.read_bytes(), stored
    c.ok('secrets: a Save answers 403 without secrets_write, 401 without an assertion, stores none with a bad change, '
         'and one audit line per change; the server log and its state hold no value')

    # ^ Unpairing drops the device's passkey.
    assert keys.request('POST', '/api/logout', {})[0] == 200
    assert 'Passkey keys phone' in c.cli('secret', 'list', '--log').stdout
    c.ok('secrets: unpairing a device drops its passkey')

    if c.browser:
        # ^ The page's lists as the mockups draw them: GITHUB_TOKEN in Global only, PROJECT_KEY in the project.
        for name in ('NEW_TOKEN', 'GITHUB_TOKEN'):
            c.cli('secret', 'remove', name, '-p', 'project')
        code = c.cli('web', 'pair', '--site', files['keys']).stdout.splitlines()[0].rsplit(' ', 1)[1]
        passkey = c.cli('web', 'pair', '--site', files['keys'], '--passkey').stdout.splitlines()[0].rsplit(' ', 1)[1]
        result = c.check(c.work, [c.node, str(HERE / 'web-passkeys.mjs'), origin + '/', code, passkey, GLOBAL, str(c.captures)], timeout=180)
        assert result.returncode == 0, result.stdout + result.stderr
        c.ok('secrets: real browser, ' + result.stdout.strip().splitlines()[-1])


def _up(site):
    try:
        return site.request('GET', '/manifest.webmanifest', shape='stripped')[0] == 200
    except OSError:
        return False

#!/usr/bin/env python3
"""The `memory` contract (docs/memory.md) against a real program.

python3 -B scripts/test-memory.py "target/debug/wsx memory"
python3 -B scripts/test-memory.py "python3 /path/to/memory.py"

The argument is the command prefix; every call is `<prefix> <command> --scope S --json ...` in a
temp HOME and state folder. The part that reads the store's log (old text kept, torn last line)
runs when `status` names a folder with a records.jsonl, i.e. wsx's store; so does the search
backend part, which runs wsx against scripts/fake-memory-backend.py.
"""
import calendar
import time
import json
import os
import shlex
import shutil
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor

if len(sys.argv) != 2:
    sys.exit(__doc__)
PREFIX = shlex.split(sys.argv[1])
# ^ Every call runs in a work folder, so a program path given relative to this folder is made absolute.
PREFIX = [os.path.abspath(a) if os.path.exists(a) else a for a in PREFIX]
TMP = tempfile.mkdtemp(prefix='wsx-memory-')
WORK = os.path.join(TMP, 'work')
os.makedirs(os.path.join(WORK, 'docs'))
open(os.path.join(WORK, 'docs', 'note.md'), 'w').write('a note\n')
# ^ Every store runs in the temp home below. The vault root and any wsx state variable of the caller
# (WSX_TASK_BROKER, WSX_TASK_FROM, WSX_MEMORY_RULES, ...) are dropped: a program under test can never
# read or write the owner's real vault or project stores. The calls that need one set it themselves.
ENV = {k: v for k, v in os.environ.items() if k != 'NOTEVAULT_ROOT' and not k.startswith('WSX_')}
ENV.update(HOME=TMP, XDG_STATE_HOME=os.path.join(TMP, 'state'), XDG_CONFIG_HOME=os.path.join(TMP, 'config'))
SCOPE = 'contract'


def run(*args, text=None, scope=SCOPE, cwd=WORK, env=None):
    cmd = PREFIX + list(args) + (['--scope', scope] if scope else []) + ['--json']
    done = subprocess.run(cmd, input=text, capture_output=True, text=True, cwd=cwd, env={**ENV, **(env or {})}, timeout=60)
    return done.returncode, done.stdout, done.stderr


def ok(*args, **kw):
    code, out, err = run(*args, **kw)
    check(code == 0, f'{args} exit {code}: {err}')
    return json.loads(out)


def check(condition, message):
    if not condition:
        print(f'FAIL: {message}')
        cleanup()
        sys.exit(1)


def cleanup():
    shutil.rmtree(TMP, ignore_errors=True)


def exits(want, *args, **kw):
    code, out, err = run(*args, **kw)
    check(code == want, f'{args}: want exit {want}, got {code}: {out}{err}')
    return err


def add(slug, text, kind='episode', by=None, source='task:1'):
    extra = ['--verified-by', by] if by else []
    return ok('add', '--kind', kind, '--slug', slug, '--text-file', '-', '--source', source, *extra, text=text)


def store_dir(pid):
    """A project's memory store: the project's folder of the workstream data."""
    return os.path.join(ENV['XDG_STATE_HOME'], 'wsx', 'workstreams', 'data', pid, 'memory')


# ^ The project's transcripts are its workstream state: `workstreams/schema.json` marks a store as migrated and
# `workstreams/projects/<id>.json` holds the messages and proposals a project scope's search reads.
SETTINGS = {'context_limits': {'soft_cap': 500000, 'hard_cap': 800000, 'soft_window_frac': [3, 5], 'hard_window_frac': [4, 5], 'output_reserve': 32000},
            'land_mode': 'choose', 'auto_land': True, 'evidence_ttl_ms': 604800000, 'idle_park_ms': 900000,
            'default_agent': {'adapter': 'claude', 'model': 'opus', 'effort': 'high', 'level': 1}, 'lead': {'direct_write': False, 'trusted': False}, 'lanes': 2}
STATES = {}


def stage(pid, name='proj'):
    """Write the project's workstream state (the messages and proposals added so far) in a valid store."""
    state = STATES.setdefault(pid, {'project_id': pid, 'name': name, 'messages': [], 'workstreams': [], 'items': [], 'proposals': [],
                                    'next_id': 1000, 'next_proposal_id': 1000, 'settings': SETTINGS})
    root = os.path.join(ENV['XDG_STATE_HOME'], 'wsx', 'workstreams')
    os.makedirs(os.path.join(root, 'projects'), mode=0o700, exist_ok=True)
    for folder in (os.path.dirname(root), root, os.path.join(root, 'projects')):
        os.chmod(folder, 0o700)  # ^ wsx refuses a state folder others can read.
    open(os.path.join(root, 'schema.json'), 'w').write(json.dumps({'version': 1}))
    open(os.path.join(root, 'projects', pid + '.json'), 'w').write(json.dumps(state))
    return state


def say(pid, n, text, author='owner', ms=None, conversation=None):
    """Message `n` of the project's workstream state: the owner's, in the Front, unless told otherwise."""
    state = stage(pid)
    state['messages'] = [m for m in state['messages'] if m['id'] != n]
    state['messages'].append({'id': n, 'conversation': conversation or {'kind': 'front'}, 'author': {'kind': author}, 'body': text,
                              'created_ms': ms or 1000 + n, 'kind': 'chat', 'state': 'answered'})
    stage(pid)


def propose(pid, n, title, summary='', state='landed'):
    """Proposal `n` of the project: a landed one verifies `task:<n>`; its title and summary are searched."""
    ws = stage(pid)
    ws['proposals'] = [p for p in ws['proposals'] if p['id'] != n]
    ws['proposals'].append({'id': n, 'workstream': 1, 'batch': 1, 'title': title, 'summary': summary, 'state': state,
                            'created_ms': 1000 + n, 'updated_ms': 2000 + n})
    stage(pid)


def counts():
    return ok('status')['counts']


def slugs(query, *flags):
    return [hit['slug'] for hit in ok('search', query, *flags)]


# add: a rule needs verified_by, an episode does not
record = add('indent-rule', 'Indent with tabs in the shell scripts.', kind='rule', by='docs/note.md')
check(record['slug'] == 'indent-rule' and record['status'] == 'active' and record['kind'] == 'rule', record)
check(record['verified_by'] == 'docs/note.md' and record['source'] == 'task:1' and record['updated'] > 0, record)
for bad in (None, '../work/docs/note.md', '/etc/passwd', 'docs/missing.md', 'owner:abc', 'owner:', 'nonsense',
            'owner:2026-11-11', 'owner:transcript', 'owner:transcript:', 'owner:transcript:missing.jsonl', 'owner:transcript:docs',
            'owner:transcript:docs/note.md#L0', 'owner:transcript:docs/note.md#Lx', 'owner:transcript:#L1'):
    extra = ['--verified-by', bad] if bad else []
    exits(2, 'add', '--kind', 'rule', '--slug', 'bad', '--text-file', '-', '--source', 'task:1', *extra, text='Never stored.')
add('owner-rule', 'Ship small changes.', kind='rule', by='owner:12')
exits(2, 'add', '--kind', 'fact', '--slug', 'f', '--text-file', '-', '--source', 'bogus', '--verified-by', 'owner:1', text='x')
exits(2, 'add', '--kind', 'bogus', '--slug', 'f', '--text-file', '-', '--source', 'task:1', text='x')
exits(2, 'add', '--kind', 'episode', '--slug', 'Bad Slug', '--text-file', '-', '--source', 'task:1', text='x')
LIMIT = ok('status')['limits']['text_bytes']
check(isinstance(LIMIT, int) and LIMIT > 0, 'status declares limits.text_bytes')
exits(2, 'add', '--kind', 'episode', '--slug', 'big', '--text-file', '-', '--source', 'task:1', text='x' * (LIMIT + 1))
check(counts()['active'] == 2, counts())

# NOOP: a duplicate returns the old record and writes nothing
again = add('other-slug', 'indent with TABS  in the shell   scripts.', kind='rule', by='owner:13')
check(again['slug'] == 'indent-rule' and counts()['active'] == 2, again)
exits(2, 'add', '--kind', 'episode', '--slug', 'indent-rule', '--text-file', '-', '--source', 'task:1', text='Different words entirely.')

# search: words, score, excerpt, no hit is []
add('long', 'zebra ' + 'y' * 400)
hits = ok('search', 'tabs shell')
check([h['slug'] for h in hits] == ['indent-rule'], hits)
hit = hits[0]
check({'slug', 'path', 'kind', 'status', 'score', 'excerpt'} <= set(hit), hit)
check(0 < hit['score'] <= 1 and hit['status'] == 'active' and hit['kind'] == 'rule', hit)
check(ok('search', 'tabs unknownword')[0]['score'] < hit['score'], 'a missing word lowers the score')
check(ok('search', 'zebra')[0]['excerpt'] == ('zebra ' + 'y' * 400)[:240], 'excerpt is 240 characters')
check(ok('search', 'nothingmatches') == [], 'no hit is []')
check(slugs('tabs', '--kind', 'episode') == [], '--kind filters')
check(len(ok('search', 'zebra tabs ship', '--limit', '1')) == 1, '--limit')

# update: the text changes, the old text is not found any more
updated = ok('update', '--slug', 'indent-rule', '--text-file', '-', '--source', 'task:2', text='Indent with spaces in the shell scripts.', scope=SCOPE)
check(updated['text'].startswith('Indent with spaces') and updated['source'] == 'task:2', updated)
check(slugs('spaces') == ['indent-rule'] and slugs('tabs') == [], 'search reads the new text')
exits(1, 'update', '--slug', 'no-such', '--text-file', '-', '--source', 'task:2', text='x')
exits(2, 'update', '--slug', 'indent-rule', '--source', 'task:2')
exits(2, 'update', '--slug', 'indent-rule', '--status', 'failed', '--source', 'task:2')

# INVALIDATE: out of search unless --include-inactive. supersede deletes the old record at once.
failed = ok('update', '--slug', 'owner-rule', '--status', 'failed', '--lesson', 'It slowed review.', '--source', 'task:3')
check(failed['status'] == 'failed' and failed['lesson'] == 'It slowed review.', failed)
check(slugs('ship') == [] and slugs('ship', '--include-inactive') == ['owner-rule'], 'failed record')
add('newer', 'Spaces everywhere, in the shell scripts too.', kind='episode')
old = ok('supersede', 'indent-rule', 'newer', '--source', 'task:4')
check(old['slug'] == 'indent-rule' and old['status'] == 'superseded' and old['superseded_by'] == 'newer', old)
check('indent-rule' not in slugs('indent', '--include-inactive'), 'a superseded record is deleted')
exits(1, 'get', 'indent-rule')
exits(1, 'supersede', 'indent-rule', 'newer', '--source', 'task:4')
exits(1, 'supersede', 'no-such', 'newer', '--source', 'task:4')
exits(1, 'supersede', 'newer', 'no-such', '--source', 'task:4')
exits(2, 'supersede', 'newer', 'newer', '--source', 'task:4')
check(counts()['active'] == 2 and counts()['failed'] == 1 and not counts().get('superseded'), counts())

# status, reindex, list
status = ok('status')
check(status['scope'] == SCOPE and status['backend'] and status['search'] == {'network': False, 'model': False}, status)
check(ok('reindex') == {'scope': SCOPE, 'ok': True}, 'reindex')
check(SCOPE in [row['scope'] for row in ok('list', scope=None)], 'list names the scope')

# two writers at once: every record is kept
before = counts()['active']
with ThreadPoolExecutor(8) as pool:
    results = list(pool.map(lambda n: run('add', '--kind', 'episode', '--slug', f'c{n}', '--text-file', '-', '--source', 'task:5',
                                          text=f'word{n}'), range(40)))
check(all(code == 0 for code, _, _ in results), [r for r in results if r[0]])
check(counts()['active'] == before + 40, counts())
check(all(slugs(f'word{n}') == [f'c{n}'] for n in (0, 17, 39)), 'concurrent records are found')

# the text limit is the store's own: exactly the limit is stored, one byte more is exit 2
ok('add', '--kind', 'episode', '--slug', 'edge', '--text-file', '-', '--source', 'task:1', text='y' * LIMIT, scope='extras')
exits(2, 'update', '--slug', 'edge', '--text-file', '-', '--source', 'task:1', text='z' * (LIMIT + 1), scope='extras')
check(ok('status', scope='extras')['limits']['text_bytes'] == LIMIT, 'the limit is the same in every scope of the store')

# verified_by owner:transcript:<file>[#L<n>]: owner words outside wsx, the file must exist; owner:<digits> stays
transcript = os.path.join(TMP, 'owner-session.jsonl')
open(transcript, 'w').write('{"role":"user"}\n{"role":"user"}\n')
for n, by in enumerate(('owner:transcript:%s' % transcript, 'owner:transcript:%s#L2' % transcript, 'owner:transcript:docs/note.md#L1')):
    stored = add('said-%d' % n, 'The owner said so outside wsx, number %d.' % n, kind='rule', by=by, source='transcript:session')
    check(stored['verified_by'] == by, stored)
exits(2, 'add', '--kind', 'rule', '--slug', 'gone', '--text-file', '-', '--source', 'task:1', '--verified-by',
      'owner:transcript:%s' % os.path.join(TMP, 'missing.jsonl'), text='A transcript that is not there.')


# dotfiles #38: a url form, `_` in a scope, description and keywords, `.` inside a slug
URLS = ('https://example.com/a?b=1#c', 'http://example.org:8080/x', 'https://sub.example.co.kr/')
for n, url in enumerate(URLS):
    stored = add('web-%d' % n, 'A page on the web, number %d.' % n, kind='fact', by='url:' + url, source='url:' + url)
    check(stored['verified_by'] == 'url:' + url and stored['source'] == 'url:' + url, stored)
for bad in ('ftp://example.com/a', 'https://', 'https:///path', 'https://exa mple.com/', 'javascript:alert(1)', 'https://user@example.com/',
            'example.com', 'https://example.com:99999999/', 'https://-bad.com/', 'https://example.com/\x01'):
    exits(2, 'add', '--kind', 'fact', '--slug', 'badurl', '--text-file', '-', '--source', 'task:1', '--verified-by', 'url:' + bad, text='Never stored.')
    exits(2, 'add', '--kind', 'episode', '--slug', 'badurl', '--text-file', '-', '--source', 'url:' + bad, text='Never stored.')
check(slugs('badurl') == [], 'a refused url stores nothing')
# ^ A URL is checked as text and never fetched: this host does not exist, and the add is instant.
add('no-fetch', 'The page is never fetched.', kind='fact', by='url:https://never-fetched.invalid/page', source='url:https://never-fetched.invalid/page')

ok('add', '--kind', 'fact', '--slug', 'vault-note', '--text-file', '-', '--source', 'task:1', '--verified-by', 'docs/note.md',
   text='A note in a vault folder.', scope='pet_ai_factory')
check(ok('status', scope='pet_ai_factory')['scope'] == 'pet_ai_factory' and 'pet_ai_factory' in [r['scope'] for r in ok('list', scope=None)], 'scope with _')
for bad in ('Pet', 'pet ai', 'pet.ai', 'pet/ai'):
    exits(2, 'status', scope=bad)

described = ok('add', '--kind', 'fact', '--slug', 'release-0.10.0', '--text-file', '-', '--source', 'task:1', '--verified-by', 'docs/note.md',
               '--description', 'Notes of the first stable cut', '--keywords', 'changelog, tagging,changelog,,hotfix', text='Version ten shipped on a Friday.')
check(described['description'] == 'Notes of the first stable cut' and described['keywords'] == ['changelog', 'tagging', 'hotfix'], described)
got = ok('get', 'release-0.10.0')
check(got['description'] == described['description'] and got['keywords'] == described['keywords'] and got['text'] == described['text'], got)
exits(1, 'get', 'no-such-record')
for word in ('tagging', 'stable', 'friday'):
    found = ok('search', word)
    check([h['slug'] for h in found] == ['release-0.10.0'], (word, found))
check(found[0]['description'] == described['description'] and found[0]['keywords'] == described['keywords'], 'a hit shows description and keywords')
changed = ok('update', '--slug', 'release-0.10.0', '--keywords', 'hotfix,backport', '--source', 'task:2')
check(changed['keywords'] == ['hotfix', 'backport'] and changed['description'] == described['description'] and changed['text'] == described['text'], changed)
check(slugs('tagging') == [] and slugs('backport') == ['release-0.10.0'], 'keywords are searched as they are now')
check(ok('update', '--slug', 'release-0.10.0', '--description', 'Cut notes', '--source', 'task:2')['description'] == 'Cut notes', 'description alone')
check(ok('get', 'release-0.10.0')['keywords'] == ['hotfix', 'backport'], 'an update without keywords keeps them')
exits(2, 'update', '--slug', 'release-0.10.0', '--description', 'two\nlines', '--source', 'task:2')
exits(2, 'add', '--kind', 'episode', '--slug', 'long-keyword', '--text-file', '-', '--source', 'task:1', '--keywords', 'k' * 65, text='x')
check(ok('get', 'newer').get('keywords', []) == [] and 'description' not in ok('get', 'newer'), 'a record without them shows none')
for slug in ('v1.2', 'a.b.c-1'):
    check(add(slug, 'Dotted slug %s.' % slug)['slug'] == slug, slug)
for bad in ('.a', 'a.', 'a..b', '-a', 'A.b', 'a_b', 'a b', 'ü'):
    exits(2, 'add', '--kind', 'episode', '--slug', bad, '--text-file', '-', '--source', 'task:1', text='x')
exits(2, 'update', '--slug', 'v1.2', '--source', 'task:2')

# a run never reads the caller's WSX_* or NOTEVAULT_ROOT (the real vault and stores)
check('NOTEVAULT_ROOT' not in ENV and not [k for k in ENV if k.startswith('WSX_')], 'the call environment is clean')


def backend_part():
    """wsx with a search backend (docs/memory.md "Search backend"): hits merge by score, exit 3, a hang
    and bad output fall back to the built-in with a notice on stderr and clean JSON on stdout."""
    fake = os.path.join(os.path.dirname(os.path.abspath(__file__)), 'fake-memory-backend.py')
    config = (os.path.join(TMP, 'Library', 'Application Support') if sys.platform == 'darwin' else ENV['XDG_CONFIG_HOME'])
    path = os.path.join(config, 'wsx', 'config-v2.toml')
    with open(path, 'a') as file:
        file.write('\n[memory]\nbackend = ["python3", "%s"]\n' % fake)
    calls = os.path.join(TMP, 'backend-calls.jsonl')
    hits = os.path.join(TMP, 'backend-hits.json')

    def hit(slug, score, **more):
        return {'slug': slug, 'scope': SCOPE, 'path': '/vault/%s.md' % slug, 'kind': 'fact', 'status': 'active', 'score': score,
                'excerpt': 'external %s' % slug, **more}

    def call(*args, mode='ok', **kw):
        env = {'FAKE_MEMORY_MODE': mode, 'FAKE_MEMORY_HITS': hits, 'FAKE_MEMORY_LOG': calls}
        return run(*args, env=env, **kw)

    json.dump([hit('vault-note', 0.99), hit('long', 0.0001, kind='episode'), hit('retired', 0.9, status='superseded'), hit('wrong-kind', 0.8, kind='episode')],
              open(hits, 'w'))
    code, out, err = call('search', 'zebra', '--kind', 'fact', '--limit', '5')
    found = json.loads(out)
    check(code == 0 and 'unavailable' not in err, (code, err))  # ^ The torn line of the part above still earns its own notice.
    # ^ The built-in 'long' is an episode: the kind filter holds for the backend's hits too, and a superseded hit needs --include-inactive.
    check([h['slug'] for h in found] == ['vault-note'], found)
    code, out, err = call('search', 'zebra', '--limit', '5')
    found = json.loads(out)
    check([h['slug'] for h in found] == ['vault-note', 'wrong-kind', 'long'] and found[0]['scope'] == SCOPE, found)
    check(found[2]['score'] > 0.0001 and found[2]['path'].endswith('records.jsonl'), 'a slug in both stores keeps the higher score (the built-in)')
    check(len(json.loads(call('search', 'zebra', '--limit', '1')[1])) == 1, 'the limit holds for the merge')
    check('retired' in [h['slug'] for h in json.loads(call('search', 'zebra', '--include-inactive')[1])], '--include-inactive reaches the backend')
    seen = [json.loads(line) for line in open(calls)]
    first = seen[0]
    check(first[0] == 'search' and first[first.index('--scope') + 1] == SCOPE and '--json' in first and first[-2:] == ['--', 'zebra'], first)
    check(first[first.index('--kind') + 1] == 'fact' and first[first.index('--limit') + 1] == '5', first)

    for mode, why in (('exit3', 'exit 3'), ('exit1', 'exit 1'), ('garbage', 'no list of hits')):
        code, out, err = call('search', 'zebra', mode=mode)
        check(code == 0 and [h['slug'] for h in json.loads(out)] == ['long'], (mode, code, out))
        check('unavailable' in err and why in err and 'built-in answered' in err, (mode, err))
    started = time.time()
    code, out, err = call('search', 'zebra', mode='hang')
    took = time.time() - started
    check(code == 0 and [h['slug'] for h in json.loads(out)] == ['long'] and 'no answer in 10 s' in err, (code, out, err))
    check(9 <= took < 30, 'the backend call stops at 10 s: %.1f s' % took)

    state = json.loads(call('status')[1])
    check(state['backend'].endswith('fake-memory-backend.py') and state['search'] == {'network': True, 'model': False}, state)
    check('backend_error' not in state and state['limits']['text_bytes'] == LIMIT, state)
    down = json.loads(call('status', mode='exit3')[1])
    check(down['search'] == {'network': False, 'model': False} and 'locked' in down['backend_error'], down)
    check(call('reindex')[0] == 0 and json.loads(open(calls).readlines()[-1])[0] == 'reindex', 'reindex reaches the backend')
    check(call('reindex', mode='exit3')[0] == 3, 'a backend that cannot reindex is exit 3')

    json.dump([{'slug': 'loose', 'kind': 'fact', 'score': 7, 'excerpt': 'q' * 300}], open(hits, 'w'))
    loose = next(h for h in json.loads(call('search', 'zebra')[1]) if h['slug'] == 'loose')
    check((loose['scope'], loose['status'], loose['score'], loose['excerpt']) == (SCOPE, 'active', 1.0, 'q' * 240), loose)
    # recall: the top 5 by score of the top 20, backend and built-in together
    json.dump([hit('r%d' % n, 0.9 - n / 20) for n in range(8)], open(hits, 'w'))
    code, out, err = call('recall', 'zebra')
    check(code == 0 and [h['slug'] for h in json.loads(out)] == ['r0', 'r1', 'r2', 'r3', 'r4'], (code, out, err))
    check(call('recall', 'zebra', mode='exit3')[0] == 0 and [h['slug'] for h in json.loads(call('recall', 'zebra', mode='exit3')[1])] == ['long'], 'recall falls back')
    exits(2, 'recall', '!!!')
    with open(path) as file:
        text = file.read()
    with open(path, 'w') as file:
        file.write(text[:text.index('\n[memory]')] + '\n')


def notes_part(pid, notes):
    """The manager's notes of a project (docs/memory.md "Notes"): old notes files are refused, not
    imported; the views are rendered from the records with each rule's date and words, the write
    path writes the record and then the view, a new rule names the close ones, and a hand edit is
    reported."""
    # ^ The owner's words stand in an owner message of the project's workstream state; message 8 is the system's.
    say(pid, 7, 'From now on, never paste secrets in chat, ever.')
    say(pid, 8, 'never paste secrets', author='system')
    say(pid, 9, 'Keep the store in sqlite.')
    say(pid, 10, 'Always ship small changes with a readme.')
    # ^ Notes from before the store are views no render has hashed: the views the facts above rendered are forgotten.
    shutil.rmtree(notes, ignore_errors=True)
    os.remove(os.path.join(os.path.dirname(notes), 'views.json'))
    os.makedirs(notes, mode=0o700)
    legacy = {
        'decisions.md': '- 2026-10-22 keep the store in sqlite\n- 2026-10-22 never   paste secrets  in chat\n',
        'context.md': '# proj\nSection line two.\n- #3: first memo\n',
    }
    for name, text in legacy.items():
        open(os.path.join(notes, name), 'w').write(text)
    view = lambda name: open(os.path.join(notes, name)).read()
    check(ok('status', scope=pid)['drift'] == [], 'old notes are no drift')

    before = ok('status', scope=pid)['counts']
    # old notes: a rule or fact write is refused with the release that imports them; no record, no view.
    # An episode is stored and leaves the notes as they are.
    for args in (('add', '--kind', 'fact', '--slug', 'early', '--text-file', '-', '--source', 'task:1', '--verified-by', 'README.md'),
                 ('update', '--slug', 'early', '--text-file', '-', '--source', 'task:1'),
                 ('supersede', 'early', 'later', '--source', 'task:1')):
        code, out, err = run(*args, text='x', scope=pid)
        check(code == 3 and 'v0.43.0' in err and 'wsx memory import' in err, (args[0], code, err))
    check(ok('status', scope=pid)['counts'] == before, 'a refused write stores no record')
    ok('add', '--kind', 'episode', '--slug', 'handover-early', '--text-file', '-', '--source', 'task:1', text='x', scope=pid)
    check(ok('status', scope=pid)['counts'] != before, 'an episode is stored beside old notes')
    check(all(view(name) == text for name, text in legacy.items()), 'a write leaves the old notes byte for byte')
    for name in legacy:
        os.remove(os.path.join(notes, name))

    # the first records: rules with the owner's words, a section and memos
    today = time.strftime('%Y-%m-%d', time.gmtime())
    for slug, words, msg, text in (('sqlite', 'Keep the store in sqlite', 9, 'Keep the store in sqlite.'),
                                   ('paste', 'never   paste secrets  in chat', 7, 'Never paste secrets in chat.'),
                                   ('ship-readme', 'Always ship small changes with a readme.', 10, 'Ship small changes with a readme.')):
        ok('add', '--kind', 'rule', '--slug', slug, '--text-file', '-', '--source', 'msg:%d' % msg, '--verified-by', 'owner:%d' % msg,
           '--words', words, text=text, scope=pid)
    for slug, text in (('section-1', '# proj'), ('section-2', 'Section line two.')):
        ok('add', '--kind', 'fact', '--slug', slug, '--text-file', '-', '--source', 'task:1', '--verified-by', 'README.md', text=text, scope=pid)
    for n, text in ((1, 'oldest memo'), (3, 'first memo'), (4, 'second memo text')):
        ok('add', '--kind', 'episode', '--slug', 'memo-%d-x' % n, '--text-file', '-', '--source', 'task:%d' % n, text=text, scope=pid)
    # ^ A rule's line is its text, the owner's words quoted after it unless the text holds them.
    shown = {'decisions.md': ''.join('- %s %s\n' % (today, w) for w in ('Keep the store in sqlite.', 'Never paste secrets in chat. — "never   paste secrets  in chat"',
                                                                         'Ship small changes with a readme. — "Always ship small changes with a readme."')),
             'context.md': '# proj\nSection line two.\n- #1: oldest memo\n- #3: first memo\n- #4: second memo text\n'}
    for name, text in shown.items():
        check(view(name) == text, (name, view(name)))
    check({h['kind'] for h in ok('search', 'sqlite', scope=pid)} == {'rule', 'message'}, 'the lines of a view are searched as records, not twice')
    rule = next(h for h in ok('search', 'paste secrets', '--kind', 'rule', scope=pid))
    kept = ok('get', rule['slug'], scope=pid)
    check(kept['words'] == 'never   paste secrets  in chat' and kept['status'] == 'active' and kept['kind'] == 'rule', kept)

    # the write path: the record, then the view; the owner's words must stand in their message
    new = ['add', '--kind', 'rule', '--slug', 'no-secrets', '--text-file', '-', '--source', 'msg:7', '--verified-by', 'owner:7']
    added = ok(*new, '--words', 'never paste secrets in chat', text='Never paste secrets into chat messages.', scope=pid)
    check([h['slug'] for h in added['similar']][:1] == [rule['slug']] and all(0.09 <= h["score"] <= 1 for h in added['similar']), added)
    check(view('decisions.md') == shown['decisions.md'] + '- %s Never paste secrets into chat messages. — "never paste secrets in chat"\n' % today, view('decisions.md'))
    base = ['add', '--kind', 'rule', '--slug', 'bad-words', '--text-file', '-']
    exits(2, *base, '--source', 'msg:7', '--verified-by', 'owner:7', '--words', 'ship secrets in chat', text='x y z', scope=pid)
    exits(2, *base, '--source', 'msg:7', '--verified-by', 'owner:9', '--words', 'never paste secrets', text='x y z', scope=pid)
    exits(2, *base, '--source', 'msg:8', '--verified-by', 'owner:8', '--words', 'never paste secrets', text='x y z', scope=pid)  # not the owner's
    exits(2, *base, '--source', 'msg:99', '--verified-by', 'owner:99', '--words', 'never paste secrets', text='x y z', scope=pid)
    exits(2, 'add', '--kind', 'fact', '--slug', 'f-words', '--text-file', '-', '--source', 'msg:7', '--verified-by', 'owner:7', '--words', 'never paste',
          text='x y z', scope=pid)
    check(view('decisions.md').count('\n') == 4, 'a refused rule writes no line')

    # supersede, by command and in one call with --supersedes: the old record and its line in decisions.md are deleted
    old = ok('supersede', rule['slug'], 'no-secrets', '--source', 'msg:7', scope=pid)
    check(old['status'] == 'superseded' and old['superseded_by'] == 'no-secrets', old)
    check('never   paste secrets  in chat' not in view('decisions.md') and not os.path.exists(os.path.join(notes, 'decisions-archive.md')), 'no archive view')
    exits(1, 'get', rule['slug'], scope=pid)
    again = ok('add', '--kind', 'rule', '--slug', 'no-secrets-2', '--text-file', '-', '--source', 'msg:7', '--verified-by', 'owner:7',
               '--words', 'never paste secrets', '--supersedes', 'no-secrets', text='Never paste secrets, tokens or keys into chat or logs.', scope=pid)
    check(again['status'] == 'active' and again['slug'] == 'no-secrets-2', again)
    exits(1, 'get', 'no-secrets', scope=pid)
    check(view('decisions.md').endswith('- %s Never paste secrets, tokens or keys into chat or logs. — "never paste secrets"\n' % today), view('decisions.md'))
    exits(1, 'add', '--kind', 'rule', '--slug', 'r3', '--text-file', '-', '--source', 'msg:7', '--verified-by', 'owner:7', '--supersedes', 'no-such',
          text='A third rule.', scope=pid)
    check(view('decisions.md').count('\n') == 3, 'a refused supersedes stores nothing')

    # memos and the section lines are records too
    ok('add', '--kind', 'episode', '--slug', 'memo-9-aaaa', '--text-file', '-', '--source', 'task:9', text='fixed the flaky test', scope=pid)
    check(view('context.md') == shown['context.md'] + '- #9: fixed the flaky test\n', view('context.md'))
    section = next(h['slug'] for h in ok('search', 'Section line two', '--kind', 'fact', scope=pid))
    ok('update', '--slug', section, '--text-file', '-', '--source', 'msg:7', text='Section line two, fixed.', scope=pid)
    check(view('context.md').splitlines()[:2] == ['# proj', 'Section line two, fixed.'], view('context.md'))

    # a hand edit is reported, kept and not merged
    open(os.path.join(notes, 'decisions.md'), 'a').write('- 2026-11-05 sneaky hand edit\n')
    state = ok('status', scope=pid)['drift']
    check(len(state) == 1 and state[0]['view'] == 'decisions.md' and state[0]['added'] == ['- 2026-11-05 sneaky hand edit'] and state[0]['removed'] == [], state)
    check('sneaky' in view('decisions.md'), 'status writes nothing')
    code, out, err = run('add', '--kind', 'episode', '--slug', 'after-edit', '--text-file', '-', '--source', 'task:1', text='A write after the edit.', scope=pid)
    check(code == 0 and 'decisions.md was edited by hand' in err and 'decisions.md.drift' in err, (code, err))
    check('sneaky' not in view('decisions.md') and '- 2026-11-05 sneaky hand edit' in view('decisions.md.drift'), 'the edit is kept in the .drift file')
    check(ok('status', scope=pid)['drift'] == [], 'the views are whole again')

    # the context view has no ceiling and no archive: every memo stays in context.md
    text = lambda n: 'memo %03d ' % n + 'word ' * 45
    with ThreadPoolExecutor(8) as pool:
        done = list(pool.map(lambda n: run('add', '--kind', 'episode', '--slug', 'memo-%d-x' % (100 + n), '--text-file', '-', '--source', 'task:5',
                                           text=text(n) + str(n), scope=pid)[0], range(150)))
    check(set(done) == {0}, done)
    main = view('context.md')
    check(len(main.encode()) > 32 * 1024 and main.startswith('# proj\n') and not os.path.exists(os.path.join(notes, 'context-archive.md')), len(main))
    check(all(('- #%d: memo %03d ' % (100 + n, n)) in main for n in range(150)), 'every memo is in context.md')

    # an owner message of a work chat is the owner's too; the words of another message are not found in it
    say(pid, 11, 'Always run the tests before you push.', conversation={'kind': 'workstream', 'id': 3})
    rule = ['add', '--kind', 'rule', '--text-file', '-', '--source', 'msg:11', '--verified-by', 'owner:11']
    ok(*rule, '--slug', 'chat-tests', '--words', 'run the tests before you push', text='Run the tests before every push.', scope=pid)
    check(ok('get', 'chat-tests', scope=pid)['kind'] == 'rule', 'the record is in the project scope')
    exits(2, *rule, '--slug', 'chat-other-words', '--words', 'never paste secrets in chat', text='x y z', scope=pid)


def start_part(pid, project):
    """The start set (docs/memory.md "Start set"): wsx only. The project is a git repository."""
    def git(*args):
        env = {**ENV, 'GIT_AUTHOR_NAME': 't', 'GIT_AUTHOR_EMAIL': 't@t', 'GIT_COMMITTER_NAME': 't', 'GIT_COMMITTER_EMAIL': 't@t'}
        return subprocess.run(['git', '-C', project, *args], check=True, capture_output=True, text=True, env=env).stdout.strip()
    for name, body in (('src/a.rs', 'a\n'), ('src/b.rs', 'b\n'), ('briefs/api.md', 'API brief: keys are trimmed.\n')):
        os.makedirs(os.path.dirname(os.path.join(project, name)), exist_ok=True)
        open(os.path.join(project, name), 'w').write(body)
    git('init', '-q')
    git('add', '.')
    git('commit', '-qm', 'one')
    sha = git('rev-parse', 'HEAD')
    open(os.path.join(project, 'wsx.config.yml'), 'w').write('memory:\n  areas:\n    "src/**": briefs/api.md\n')

    def fact(slug, text, path, kind='fact'):
        extra = ['--verified-by', 'README.md', '--commit', sha] if kind == 'fact' else []
        return ok('add', '--kind', kind, '--slug', slug, '--text-file', '-', '--source', 'task:1', '--paths', path, *extra, text=text, scope=pid)
    fact('a-fact', 'The parser of a trims every key.', 'src/a.rs')
    fact('b-fact', 'Module b sorts its keys.', 'src/b.rs')
    fact('a-episode', 'A try at a ended in a dead end.', 'src/a.rs', 'episode')
    start = lambda *files: ok('start', '--files', ','.join(files), scope=pid)['start']
    text = start('src/a.rs')
    # ^ The block holds the area brief and no record, though facts meet the file (docs/memory.md "Start set").
    check(text.startswith('Area brief briefs/api.md (files src/**):\nAPI brief: keys are trimmed.') and 'a-fact' not in text and 'a-episode' not in text, text)
    check(start('docs/x.md') == '', 'no area meets the files: no block')
    check(start('src/**').count('Area brief') == 1, 'a glob meets the area once')
    # ^ A later commit on the fact's paths: the block stays the same, and search marks nothing (no stale mark).
    open(os.path.join(project, 'src/a.rs'), 'w').write('a changed\n')
    git('commit', '-qam', 'two')
    check(start('src/a.rs') == text, 'the block does not change after a commit')
    hits = {h['slug']: h for h in ok('search', 'parser keys sorts', scope=pid)}
    check({'a-fact', 'b-fact'} <= set(hits) and not any('stale' in h for h in hits.values()), hits)
    # ^ Too many for the budget: a brief is cut and says so, the rest is named.
    briefs = {'big1.md': 'one ' * 750, 'big2.md': 'two ' * 750, 'big3.md': 'three ' * 750}
    for name, body in briefs.items():
        open(os.path.join(project, 'briefs', name), 'w').write(body)
    open(os.path.join(project, 'wsx.config.yml'), 'w').write('memory:\n  areas:\n' + ''.join(f'    "big/{n}/**": briefs/{n}\n' for n in briefs))
    text = start('big/big1.md/x', 'big/big2.md/x', 'big/big3.md/x')
    check(len(text) <= 4096 and '[cut: ' in text and 'Not shown, over the 4096-byte start budget: briefs/big3.md.' in text, text[-600:])
    # ^ Rules: those whose paths meet the files join the block after the area brief, newest first;
    # a rule with no paths, a superseded rule, a fact and a rule for other files do not.
    open(os.path.join(project, 'wsx.config.yml'), 'w').write('memory:\n  areas:\n    "src/**": briefs/api.md\n')

    said = {1: 'Keep src small', 2: 'Never sort in src', 3: 'Use tabs in src', 4: 'Docs are short', 5: 'Say it plainly', 6: 'Sort in src by name',
            7: 'Name things plainly', 8: 'Big rule'}
    for n, words in said.items():
        say(pid, 100 + n, words + ', please.')

    def rule(slug, words, msg, *extra, text=None):
        msg += 100
        code, out, err = run('add', '--kind', 'rule', '--slug', slug, '--text-file', '-', '--source', 'msg:%d' % msg, '--verified-by', 'owner:%d' % msg,
                   '--words', words, *extra, text=text or words + '.', scope=pid)
        check(code == 0 or slug == 'no-paths', f'rule {slug}: {code} {err}')
        return code, out, err
    check(rule('src-old', 'Keep src small', 1, '--paths', 'src/*')[0] == 0, 'rule src-old')
    check(rule('src-gone', 'Never sort in src', 2, '--paths', 'src/**')[0] == 0, 'rule src-gone')
    time.sleep(1.1)
    check(rule('src-new', 'Use tabs in src', 3, '--paths', 'src/a.rs,docs/z.md')[0] == 0, 'rule src-new')
    check(rule('docs-only', 'Docs are short', 4, '--paths', 'docs/**')[0] == 0, 'rule docs-only')
    code, out, err = rule('no-paths', 'Say it plainly', 5)
    check(code == 0 and "no --paths: no worker's first prompt holds it" in err, (code, err))
    check(ok('add', '--kind', 'rule', '--slug', 'src-gone2', '--text-file', '-', '--source', 'msg:106', '--verified-by', 'owner:106',
             '--words', 'Sort in src by name', '--paths', 'src/**', '--supersedes', 'src-gone', text='Sort in src by name.', scope=pid)['slug'] == 'src-gone2', 'supersede')
    text = start('src/a.rs')
    check(text.startswith('Area brief briefs/api.md') and text.index('Rule src-gone2') < text.index('Rule src-new') < text.index('Rule src-old'), text)
    check('(paths src/a.rs, docs/z.md), the owner\'s words: "Use tabs in src"\nUse tabs in src.' in text, text)
    check(not any(w in text for w in ('docs-only', 'no-paths', 'Rule src-gone ', 'a-fact')), text)
    docs = start('docs/z.md')
    check('Rule docs-only' in docs and 'Rule src-new' in docs and 'Area brief' not in docs and 'src-old' not in docs, docs)
    check(start('lib/x.rs') == '', 'no rule and no area meets lib/x.rs')
    check(rule('every-task', 'Name things plainly', 7, '--paths', '**')[0] == 0, 'rule every-task')
    check('Rule every-task' in start('lib/x.rs') and 'no-paths' not in start('lib/x.rs'), start('lib/x.rs'))
    # ^ A rule that does not fit the budget is named, not cut.
    open(os.path.join(project, 'wsx.config.yml'), 'w').write('memory:\n  areas:\n    "big/big1.md/**": briefs/big1.md\n')
    check(rule('big-rule', 'Big rule', 8, '--paths', 'big/**', text='rule ' * 240)[0] == 0, 'rule big-rule')
    text = start('big/big1.md/x')
    check(len(text) <= 4096 and 'Not shown, over the 4096-byte start budget: big-rule.' in text and 'Rule big-rule' not in text and 'Rule every-task' in text, text[-600:])
    for bad in ('../x', '/etc/passwd', ':(top)x', '-literal'):
        exits(2, 'add', '--kind', 'episode', '--slug', 'bad', '--text-file', '-', '--source', 'task:1', f'--paths={bad}', text='x', scope=pid)
    # ^ A task that has not landed is an episode with no commit or paths, whatever the call gives.
    done = ok('capture', '--task', '77', '--memo', 'It tried the thing.', '--commit', sha, '--paths', 'src/a.rs', scope=pid)
    check(done['kind'] == 'episode' and 'commit' not in done and 'paths' not in done, done)


def outside_part(pid, project):
    """Behaviour no part above noticed when it broke: who may write a rule, the capture of a landed
    task, a task's result in search, a message's quote, and the refusals of the contract."""
    deny = {'WSX_MEMORY_RULES': 'deny'}
    new = lambda slug, kind, *more: ['add', '--kind', kind, '--slug', slug, '--text-file', '-', '--source', 'task:1', *more]
    # an agent that cannot give the owner's word writes no rule, and changes or replaces none
    for args in (new('denied', 'rule', '--verified-by', 'owner:1'), ('update', '--slug', 'sqlite', '--text-file', '-', '--source', 'task:1'),
                 ('supersede', 'sqlite', 'ship-readme', '--source', 'task:1')):
        said = exits(2, *args, text='Walrus words.', scope=pid, env=deny)
        check('only a chat writes one' in said, said)
    ok(*new('allowed', 'episode'), text='An episode needs no word of the owner: ocelot.', scope=pid, env=deny)

    # capture of a landed task: a fact with the commit and the paths, one line, one record per memo
    propose(pid, 60, 'Land the narwhal')
    memo = 'Narwhal\n  memo ' + 'long ' * 80
    capture = ['capture', '--task', '60', '--memo', memo, '--commit', 'abc1234', '--paths', 'src/a.rs,src/b.rs']
    got = ok(*capture, scope=pid)
    check((got['kind'], got['verified_by'], got['source'], got['commit'], got['paths']) ==
          ('fact', 'task:60', 'task:60', 'abc1234', ['src/a.rs', 'src/b.rs']), got)
    line = ' '.join(memo.split())
    check(got['slug'].startswith('memo-60-') and len(got['text']) <= 240 and got['text'].endswith('…') and line.startswith(got['text'][:-1]), got)
    check(ok(*capture, scope=pid)['slug'] == got['slug'], 'the same memo is one record')

    # a proposal's summary (a result) and title (a task) are searched; its newest summary replaces the older one
    state_file = os.path.join(ENV['XDG_STATE_HOME'], 'wsx', 'workstreams', 'projects', pid + '.json')
    propose(pid, 61, 'Tapir cleanup', 'The okapi summary.', state='closed')
    found = ok('search', 'okapi', '--kind', 'result', scope=pid)
    check([h['slug'] for h in found] == ['proj#61'] and found[0]['path'] == state_file and found[0]['task'] == 61 and found[0]['outcome'] == 'closed', found)
    found = ok('search', 'tapir', '--kind', 'task', scope=pid)
    check([h['slug'] for h in found] == ['proj#61'] and found[0]['kind'] == 'task' and found[0]['reference'] == 'proj#61', found)
    propose(pid, 61, 'Tapir cleanup', 'The capybara summary.', state='closed')
    check(ok('search', 'capybara', '--kind', 'result', scope=pid), 'the newer summary is searched')
    check(ok('search', 'okapi', '--kind', 'result', scope=pid) == [], 'the older summary is gone')

    # a message of the project can be quoted by its id
    say(pid, 200, 'The numbat needs a quote.')
    said = ok('search', 'numbat', '--kind', 'message', scope=pid)
    check([(h['slug'], h.get('quote')) for h in said] == [('proj:200', '> message 200')], said)

    # an imported rule with no known date shows none
    log = os.path.join(store_dir(pid), 'records.jsonl')
    open(log, 'a').write(json.dumps({'op': 'add', 'slug': 'undated-rule', 'kind': 'rule', 'status': 'active', 'text': 'Keep the gecko.',
                                     'source': 'msg:1', 'updated': 1, 'undated': True}) + '\n')
    ok(*new('after-undated', 'episode'), text='A write renders the views again.', scope=pid)
    view = open(os.path.join(store_dir(pid), 'notes', 'decisions.md')).read()
    check('- Keep the gecko.\n' in view, view)

    # refusals, ties and several scopes
    exits(2, 'search', 'gecko', '--kind', 'bogus', scope=pid)
    exits(2, *new('two-titles', 'episode', '--title', 'one\ntwo'), text='x', scope=pid)
    exits(2, *new('many-keywords', 'episode', '--keywords', ','.join('k%d' % n for n in range(33))), text='x', scope=pid)
    exits(2, *new('many-paths', 'episode', '--paths', ','.join('p%d' % n for n in range(501))), text='x', scope=pid)
    exits(2, 'update', '--slug', 'allowed', '--source', 'bogus', '--text-file', '-', text='x', scope=pid)
    ok('update', '--slug', 'allowed', '--status', 'failed', '--lesson', 'No.', '--source', 'task:2', scope=pid)
    exits(2, 'update', '--slug', 'allowed', '--source', 'task:2', '--text-file', '-', text='New text of a failed record.', scope=pid)
    for slug, scope in (('tie-old', 'one'), ('tie-new', 'two')):
        ok(*new(slug, 'episode'), text='A wombat sleeps.', scope=scope)
        time.sleep(0.02)
    both = ok('search', 'wombat', '--scope', 'one', scope='two')
    check(sorted((h['scope'], h['slug']) for h in both) == [('one', 'tie-old'), ('two', 'tie-new')], both)
    check('one --scope' in exits(2, 'status', '--scope', 'one', scope='two'), 'a command takes one scope')
    ok(*new('first-kiwi', 'episode'), text='kiwi alpha', scope='ties')
    time.sleep(0.02)
    ok(*new('then-kiwi', 'episode'), text='kiwi gamma', scope='ties')
    check([h['slug'] for h in ok('search', 'kiwi', scope='ties')] == ['then-kiwi', 'first-kiwi'], 'equal scores: the newer first')


def ir_part(pid, project):
    """`memory.engine = "ir"` (docs/memory.md "Search backend"): the same contract ranked by the ir
    command over a corpus wsx writes, in wsx's own ir folder; Korean through the owner's ko preprocessor when they
    have one; a failed record, a superseded one and a lost index; without ir the built-in answers with a notice."""
    import shutil
    if not shutil.which('ir'):
        print('skip: no ir command on PATH; the ir engine is not run')
        return
    config = (os.path.join(TMP, 'Library', 'Application Support') if sys.platform == 'darwin' else ENV['XDG_CONFIG_HOME'])
    open(os.path.join(config, 'wsx', 'config-v2.toml'), 'w').write(
        f'groups = []\n[[projects]]\nname = "proj"\npath = "{project}"\n[memory]\nengine = "ir"\n')
    # ^ The owner's ir folder lends only its ko alias; wsx's ir runs in wsx's state.
    owner_ir = os.path.join(os.path.expanduser('~' + os.environ.get('USER', '')), '.config', 'ir')
    korean = 'ko:' in open(os.path.join(owner_ir, 'config.yml')).read() if os.path.exists(os.path.join(owner_ir, 'config.yml')) else False
    env = {'IR_CONFIG_DIR': owner_ir} if korean else {}
    call = lambda *args: run(*args, scope=pid, env=env)
    hits = lambda *args: json.loads(call('search', *args)[1])
    status = json.loads(call('status')[1])
    check(status['backend'] == 'ir' and 'backend_error' not in status, status)
    check([h['slug'] for h in hits('readme', '--kind', 'fact')] == ['readme'], 'ir ranks the records')
    # ^ The project's workstream messages are transcripts: ir ranks them with the records, as the same hit.
    say(pid, 500, 'Keep the readme next to the sqlite schema.', ms=5500)
    mixed = hits('sqlite schema')
    message = next((h for h in mixed if h['kind'] == 'message'), None)
    check(message and message['slug'] == 'proj:500' and message['reference'] == 'proj:500' and all(0 < h['score'] <= 1 for h in mixed),
          'ir ranks the transcripts with the records: %s' % mixed)
    # ^ A records-only search (an agent of another project gets no transcripts) shares the corpus: it leaves the
    # transcript files to the searches that have them, and a word that starts with `-` is a word, not FTS5's NOT.
    lines = os.path.join(store_dir(pid), 'corpus', 'lines')
    before = sorted(os.listdir(lines))
    code, out, err = run('search', 'schema -sqlite', scope=pid, env={**env, 'WSX_TASK_FROM': 'other-project'})
    check(code == 0 and 'unavailable' not in err and {h['kind'] for h in json.loads(out)} <= {'rule', 'fact', 'episode'}, (code, out, err))
    check(before and sorted(os.listdir(lines)) == before, 'a records-only search leaves the transcript files')
    wsx_ir = os.path.join(ENV['XDG_STATE_HOME'], 'wsx', 'ir')
    check(os.path.exists(os.path.join(wsx_ir, 'collections', 'wsx-%s.sqlite' % pid)), 'the index is in wsx\'s state')
    if korean:
        ok_add = run('add', '--kind', 'fact', '--slug', 'organ', '--text-file', '-', '--source', 'task:1', '--verified-by', 'README.md',
                     text='메모리는 내부 장기처럼 정리와 대체와 검색을 알아서 한다.', scope=pid, env=env)
        check(ok_add[0] == 0, ok_add)
        check('organ' in [h['slug'] for h in hits('메모리 검색')], 'a Korean query finds the record through the ko preprocessor')
        say(pid, 501, 'ir 디펜던시로 추가하게 해', ms=5501)
        check('proj:501' in [h['slug'] for h in hits('디펜던시')], 'a Korean owner message is found as soon as it is logged')
        check('preprocessor' in open(os.path.join(wsx_ir, 'config.yml')).read() or 'ko:' in open(os.path.join(wsx_ir, 'config.yml')).read(),
              'wsx\'s ir config holds the ko alias')
    else:
        print('skip: the owner has no ir ko preprocessor; the Korean check is not run')
    # ^ A failed record is left out unless asked for; a superseded one is gone from the corpus and every search.
    for slug, text in (('quokka-old', 'Quokkas nap at noon.'), ('quokka-new', 'Quokkas nap at dusk.')):
        check(run('add', '--kind', 'fact', '--slug', slug, '--text-file', '-', '--source', 'task:1', '--verified-by', 'README.md',
                  text=text, scope=pid, env=env)[0] == 0, slug)
    check(call('update', '--slug', 'quokka-new', '--status', 'failed', '--lesson', 'No.', '--source', 'task:2')[0] == 0, 'fail')
    check([h['slug'] for h in hits('quokkas')] == ['quokka-old'], 'a failed record is left out')
    check('quokka-new' in [h['slug'] for h in hits('quokkas', '--include-inactive')], '--include-inactive finds it')
    check(call('supersede', 'quokka-old', 'readme', '--source', 'task:3')[0] == 0, 'supersede')
    check([h['slug'] for h in hits('quokkas')] == [], 'a superseded record is gone')
    # ^ A lost index is built again from the corpus by the next search, with no notice.
    os.remove(os.path.join(wsx_ir, 'collections', 'wsx-%s.sqlite' % pid))
    code, out, err = call('search', 'readme', '--kind', 'fact')
    check(code == 0 and [h['slug'] for h in json.loads(out)] == ['readme'] and 'unavailable' not in err, (code, out, err))
    check(ok('reindex', scope=pid) == {'scope': pid, 'ok': True}, 'reindex with ir')
    # ^ Without ir on PATH the built-in answers and says why.
    bare = {'PATH': '/usr/bin:/bin', **env}
    code, out, err = run('search', 'readme', '--kind', 'fact', scope=pid, env=bare)
    check(code == 0 and [h['slug'] for h in json.loads(out)] == ['readme'] and 'memory engine ir unavailable' in err, (code, out, err))
    check(json.loads(run('status', scope=pid, env=bare)[1]).get('backend_error'), 'status names why ir is unavailable')
    # ^ The owner's `ko` preprocessor comes into wsx's ir config with `$IR_DIR` spelled out: a stand-in that
    # echoes its lines, in a state folder of its own.
    owner, state = os.path.join(TMP, 'owner-ir'), os.path.join(TMP, 'state-ko')
    os.makedirs(owner)
    open(os.path.join(owner, 'echo.sh'), 'w').write('#!/bin/sh\nexec cat\n')
    os.chmod(os.path.join(owner, 'echo.sh'), 0o755)
    open(os.path.join(owner, 'config.yml'), 'w').write('preprocessors:\n  ko: $IR_DIR/echo.sh\n')
    lent = {'IR_CONFIG_DIR': owner, 'XDG_STATE_HOME': state}
    run('add', '--kind', 'episode', '--slug', 'ibex', '--text-file', '-', '--source', 'task:1', text='An ibex climbs.', scope='kotest', env=lent)
    code, out, err = run('search', 'ibex', scope='kotest', env=lent)
    check(code == 0 and 'unavailable' not in err and [h['slug'] for h in json.loads(out)] == ['ibex'], (code, out, err))
    kept = open(os.path.join(state, 'wsx', 'ir', 'config.yml')).read()
    check(os.path.join(owner, 'echo.sh') in kept and '$IR_DIR' not in kept, kept)


def project_scope():
    """A registered project: --scope defaults to the project of the current folder."""
    import hashlib
    project = os.path.realpath(os.path.join(TMP, 'proj'))
    os.makedirs(os.path.join(project, 'sub'))
    open(os.path.join(project, 'README.md'), 'w').write('x\n')
    # ^ `dirs` takes macOS's config folder from HOME, not from XDG_CONFIG_HOME.
    config = (os.path.join(TMP, 'Library', 'Application Support') if sys.platform == 'darwin' else ENV['XDG_CONFIG_HOME'])
    os.makedirs(os.path.join(config, 'wsx'))
    open(os.path.join(config, 'wsx', 'config-v2.toml'), 'w').write(f'groups = []\n[[projects]]\nname = "proj"\npath = "{project}"\n')
    pid = 'proj-' + hashlib.sha256(project.encode()).hexdigest()[:8]
    sub = os.path.join(project, 'sub')
    code, out, err = run('add', '--kind', 'fact', '--slug', 'readme', '--text-file', '-', '--source', 'task:1',
                         '--verified-by', 'README.md', text='The project has a readme.', scope=None, cwd=sub)
    check(code == 0, f'add in a project folder: {code} {err}')
    check(ok('status', scope=None, cwd=sub)['scope'] == pid, 'the scope is the project of the current folder')
    check(os.path.exists(os.path.join(store_dir(pid), 'records.jsonl')), 'the store is in the project\'s workstream data folder')
    check([h['slug'] for h in ok('search', 'readme', scope=pid)] == ['readme'], 'the project ID names the scope')
    # ^ The path is relative to the project, not to the folder the call runs in.
    exits(2, 'add', '--kind', 'fact', '--slug', 'f2', '--text-file', '-', '--source', 'task:1', '--verified-by', 'sub/none.md', text='x', scope=None, cwd=sub)
    exits(2, 'add', '--kind', 'episode', '--slug', 'e', '--text-file', '-', '--source', 'task:1', text='x', scope=None)
    exits(2, 'add', '--kind', 'fact', '--slug', 'f3', '--text-file', '-', '--source', 'task:1', '--verified-by', 'task:9', text='x', scope=pid)
    exits(2, 'add', '--kind', 'fact', '--slug', 'f4', '--text-file', '-', '--source', 'task:1', '--verified-by', 'check:c1', text='x', scope=pid)
    check(pid in [row['scope'] for row in ok('list', scope=None, cwd=sub)], 'list names the project')
    # ^ A project scope also searches the project's transcripts: the messages and proposals of its workstream state.
    say(pid, 1, 'Always ship small changes with a readme.', ms=calendar.timegm((2026, 11, 1, 0, 0, 0)) * 1000)
    mixed = ok('search', 'readme', scope=pid)
    check({h['slug'] for h in mixed} == {'readme', 'proj:1'}, mixed)
    note = next(h for h in mixed if h['kind'] == 'message')
    check(note['unix_ms'] == calendar.timegm((2026, 11, 1, 0, 0, 0)) * 1000, 'a message is dated by its own time: %s' % note)
    check(note['status'] == 'active' and note['scope'] == pid and note['by'] == 'owner'
          and note['path'] == os.path.join(ENV['XDG_STATE_HOME'], 'wsx', 'workstreams', 'projects', pid + '.json'), note)
    check(all(0 < h['score'] <= 1 for h in mixed), mixed)
    # ^ One hit type: a transcript hit of `memory search` carries its `reference` as the slug.
    check(note['reference'] == note['slug'] and 'readme' in note['line'] and note['project'] == 'proj' and note['id'] == 1, note)
    check([h['slug'] for h in ok('search', 'readme', '--kind', 'message', scope=pid)] == ['proj:1'], '--kind message')
    check([h['slug'] for h in ok('search', 'readme', '--kind', 'fact', scope=pid)] == ['readme'], '--kind fact leaves the transcripts out')
    # ^ An agent (the broker sets WSX_TASK_FROM to its project) finds transcripts in its own project only.
    kinds = lambda project: {h['kind'] for h in json.loads(run('search', 'readme', scope=pid, env={'WSX_TASK_FROM': project})[1])}
    check(kinds(pid) == {'fact', 'message'} and kinds('other-project') == {'fact'}, 'transcripts are the own project only')
    check(ok('reindex', scope=pid) == {'scope': pid, 'ok': True}, 'reindex of a project scope')
    notes_part(pid, os.path.join(store_dir(pid), 'notes'))
    backend_part()
    start_part(pid, project)
    outside_part(pid, project)
    ir_part(pid, project)


# the store's log (wsx): the old text stays, a torn last line is skipped
log = os.path.join(status['store'], 'records.jsonl')
if os.path.exists(log):
    # ^ The old keywords of an update stay in the log; every line of a superseded record is deleted.
    check('"tagging"' in open(log).read() and 'Indent with' not in open(log).read(), 'the old text stays in the log, a deleted record leaves none')
    with open(log, 'a') as file:
        file.write('{"op":"add","slug":"torn","kind":"epis')
    code, out, err = run('search', 'zebra')
    check(code == 0 and json.loads(out)[0]['slug'] == 'long' and 'skipped' in err, f'torn line: {code} {out} {err}')
    add('late-note', 'Written after the crash.')
    check(slugs('crash') == ['late-note'] and slugs('torn') == [], 'a write after a torn line is intact')
    # ^ A record of before, with `thread`, is read and rewritten with the field kept, never made.
    adds = [json.loads(line) for line in open(log).read().splitlines() if line.startswith('{"op":"add"') and line.endswith('}')]
    old = dict(adds[-1], slug='from-a-thread', thread='chat/billing', text='Marmot lore of billing.')
    with open(log, 'a') as file:
        file.write(json.dumps(old) + '\n')
    check('from-a-thread' in slugs('marmot'), 'a record with a thread field loads')
    ok('update', '--slug', 'from-a-thread', '--status', 'failed', '--lesson', 'No.', '--source', 'task:3')
    check(open(log).read().count('"thread":"chat/billing"') >= 1, 'the old field stays in the log')
    exits(2, 'search', 'marmot', '--thread', 'chat/billing')
    exits(2, 'add', '--kind', 'fact', '--slug', 'tk', '--text-file', '-', '--source', 'task:1', '--verified-by', 'task:9', text='x')
    check(ok('status', scope='default')['counts']['active'] == 0, 'scopes are separate')
    project_scope()
else:
    print('skip: the store has no records.jsonl; log checks not run')

print('memory contract ok')
cleanup()

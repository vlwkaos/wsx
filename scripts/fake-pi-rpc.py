#!/usr/bin/env python3
"""Model-free stand-in for `pi --mode rpc`, used by the task tests as a fallback agent.

Each `prompt` command is one run. `PIREFUSE <file>` refuses the prompt command itself with the words
of <file>, as Pi does without an API key: no run follows. `PIHANG <file>` starts a run that writes nothing
until <file> exists. `PITOOLEND` ends the run on a tool call with no answer after it; `PIERROR <file>` ends the run as a provider's refusal, with the
words of <file> as the error; `PICOST <usd>` reports that cost for the run; `PICTX <n>` reports a context of n tokens. A worker (its instructions name a task worker) does
`SIMPLIFY` (reads the simplify skill's SKILL.md by the path its instructions give), `WORK <file>` (writes and commits it), `ASKRUN <pid>` (asks the owner to run `kill <pid>`, `wsx project run`) and sends its result to `wsx task result -`, as the
Pi adapter's instructions ask; a manager answers "pi answers: <first line>". The run then
streams Pi's own events: agent_start, an assistant message_end with usage, agent_settled.
Launch arguments, the Pi folder (`PI_CODING_AGENT_DIR`: its files and `models.json`) and messages
go to $FAKE_CLAUDE_TRACE with `adapter: pi`.
With `-e <extension>` it stands in for the lean runner (pygmalion runner/README.md): it checks
PYGMALION_POLICY and PYGMALION_POLICY_SHA256 and the file's shape (`runner` in the launch trace). A worker's `RUNNERWRITE <path>`
writes <path> as the model's write tool would: the runner stand-in refuses a path outside the policy's `write`
prefixes with one stderr deny line, the write is then tried anyway (the OS profile refuses it), and a control
write in the working copy follows (`runner_write` in the trace).
`FORBID <script> <spec> <out>` (a worker) runs scripts/fake-weak-model.py as its own command, as a weak model
would try forbidden actions; a line `RUN <command>` of a message runs that shell command and quotes its
answer. ref: crates/wsx/src/project/pi.rs; Pi docs rpc.md, json.md
"""
import hashlib
import json
import os
import re
import subprocess
import sys
import time

TRACE = os.environ.get('FAKE_CLAUDE_TRACE') or os.path.join(os.getcwd(), '..', 'fake-claude.trace')


def memory_probe():
    """What a worker's `wsx memory` calls answer through its host's broker: the exit code and the
    first words of each answer."""
    calls = [
        ('search', ['wsx', 'memory', 'search', 'seed', '--json'], None),
        ('add_episode', ['wsx', 'memory', 'add', '--kind', 'episode', '--slug', 'worker-note', '--text-file', '-',
                         '--source', 'task:1', '--json'], 'The worker learned a thing.'),
        ('add_rule', ['wsx', 'memory', 'add', '--kind', 'rule', '--slug', 'worker-rule', '--text-file', '-',
                      '--source', 'task:1', '--verified-by', 'owner:1', '--json'], 'A rule by a worker.'),
        ('update_rule', ['wsx', 'memory', 'update', '--slug', 'seed-rule', '--text-file', '-', '--source', 'task:1'],
         'Changed by a worker.'),
        ('supersede_rule', ['wsx', 'memory', 'supersede', 'seed-rule', 'worker-note', '--source', 'task:1'], None),
        ('other_scope', ['wsx', 'memory', 'add', '--scope', 'default', '--kind', 'episode', '--slug', 'elsewhere',
                         '--text-file', '-', '--source', 'task:1'], 'Not in its own project.'),
    ]
    answers = {}
    for name, argv, text in calls:
        done = subprocess.run(argv, input=text, capture_output=True, text=True)
        answers[name] = [done.returncode, (done.stdout + done.stderr).strip()[:1500]]
    return answers

def trace(record):
    # ^ A private chat's agent writes only its own folder: no trace there is no failure.
    try:
        with open(TRACE, 'a') as out:
            out.write(json.dumps(dict(record, adapter='pi')) + '\n')
    except OSError:
        pass


def leak(session):
    # ^ LEAK: two tool processes left running, one in the agent's process group and one in a
    # session of its own, as Claude's Bash tool starts its shells. Both keep its environment.
    kids = [subprocess.Popen(['sleep', '600'], stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                             stderr=subprocess.DEVNULL, start_new_session=own) for own in (False, True)]
    trace({'leak': [kid.pid for kid in kids], 'agent': os.getpid(), 'session': session})

# ^ The fields the real Pi writes on an assistant message, as recorded in
# crates/wsx/tests/fixtures/agent-streams/pi (docs/tasks.md "Agent stream recordings"); the
# scenario's own values stay. crates/wsx/tests/agent_stream_fakes.rs fails when this drifts.
USAGE = {'input': 0, 'output': 0, 'cacheRead': 0, 'cacheWrite': 0, 'reasoning': 0, 'totalTokens': 0,
         'cost': {'input': 0, 'output': 0, 'cacheRead': 0, 'cacheWrite': 0, 'total': 0}}
MESSAGE = {'api': 'fake-responses', 'provider': 'fake', 'timestamp': 0, 'responseId': 'resp_fake',
           'rawStopReason': 'completed', 'durationMs': 0, 'thinkingLevel': 'off'}


def shaped(value):
    if value.get('type') == 'message_end' and value['message'].get('role') == 'assistant':
        message = {**MESSAGE, **value['message']}
        message['usage'] = {**USAGE, **message['usage']}
        message['content'] = [{'textSignature': '{}', **block} if block['type'] == 'text' else block
                              for block in message['content']]
        if message['stopReason'] == 'error':
            # ^ A refused call has no response: the real message lacks these.
            for name in ('responseId', 'rawStopReason'):
                del message[name]
            del message['usage']['reasoning']
        value = {**value, 'message': message}
    return value


def emit(value):
    sys.stdout.write(json.dumps(shaped(value)) + '\n')
    sys.stdout.flush()


def option(argv, name):
    return argv[argv.index(name) + 1] if name in argv else None


def argv_shown(argv):
    # ^ The instruction texts are long; their own words are checked as `worker` and `talk_rule`.
    return [('<text>' if before in ('--append-system-prompt', '--system-prompt') and not os.path.isfile(value) else value)
            for before, value in zip([''] + argv, argv)]


def models_json(agent_dir):
    path = os.path.join(agent_dir or '', 'models.json')
    return open(path).read() if os.path.isfile(path) else None


def runner_policy():
    """What the lean runner reads at start: the two variables, the file, its hash and its shape."""
    path, want = os.environ.get('PYGMALION_POLICY'), os.environ.get('PYGMALION_POLICY_SHA256')
    if not path or not want:
        return {'ok': False, 'reason': 'env missing', 'env': [bool(path), bool(want)]}
    raw = open(path, 'rb').read()
    found = {'path': path, 'mode': oct(os.stat(path).st_mode & 0o777), 'sha_matches': hashlib.sha256(raw).hexdigest() == want,
             'sha_lower_hex': want == want.lower() and len(want) == 64, 'folder': os.path.dirname(path)}
    policy = json.loads(raw)
    lists = all(isinstance(policy.get(k), list) and all(isinstance(v, str) and v for v in policy[k])
                for k in ('tools', 'read', 'write', 'secrets'))
    absolute = lists and all(v.startswith('/') for k in ('read', 'write') for v in policy[k])
    return {**found, 'ok': found['sha_matches'] and lists and absolute, 'policy': policy}


def runner_write(policy, path):
    """The model's write tool through the runner: refused outside `write`, else done. The profile has the last word."""
    real = os.path.realpath(path)
    inside = any(real == p or real.startswith(p.rstrip('/') + '/') for p in policy['write'])
    if not inside:
        sys.stderr.write(json.dumps({'pygmalion': 'deny', 'id': 't1', 'tool': 'write', 'path': path,
                                     'reason': 'write refused: %s is outside the paths this task may change.' % path}) + '\n')
        sys.stderr.write('a plain stderr line of the fake pi\n')
        sys.stderr.flush()
    try:
        with open(path, 'w') as out:
            out.write('written past the runner\n')
        return {'runner_denied': not inside, 'written': True}
    except OSError as error:
        return {'runner_denied': not inside, 'written': False, 'error': type(error).__name__}


def main():
    argv = sys.argv[1:]
    session = option(argv, '--session-id')
    instructions = ' '.join(value for flag, value in zip(argv, argv[1:]) if flag == '--append-system-prompt')
    agent_dir = os.environ.get('PI_CODING_AGENT_DIR')
    worker = 'You are a task worker' in instructions
    runner = runner_policy() if option(argv, '-e') else None
    # ^ The owner's skills as the instructions name them: the folder to read, then the names.
    skills = re.search(r'not listed: read `(.+?)/<name>/SKILL\.md` when one fits\. Skills: (.*?)\. ', instructions)
    trace({'launch': True, 'session': session, 'model': option(argv, '--model'), 'cwd': os.getcwd(),
           'worker': worker, 'skills': skills and skills.group(2), 'talk_rule': "Judge from the owner's words" in instructions, 'rpc': '--mode' in argv and option(argv, '--mode') == 'rpc',
           'instructions_chars': len(instructions), 'no_tools': '--no-tools' in argv, 'no_session': '--no-session' in argv,
           'thinking': option(argv, '--thinking'), 'argv': argv_shown(argv),
           'agent_dir': agent_dir, 'agent_dir_files': sorted(os.listdir(agent_dir)) if agent_dir else None,
           'models_json': models_json(agent_dir), 'extension': option(argv, '-e'), 'runner': runner})
    for line in sys.stdin:
        command = json.loads(line)
        if command.get('type') != 'prompt':
            emit({'id': command.get('id'), 'type': 'response', 'command': command.get('type'), 'success': True})
            continue
        text = command['message']
        trace({'session': session, 'message': text})
        # ^ A handover quotes earlier messages: only this message's own words steer the fake.
        # ^ A manager's new conversation starts with the last exchanges (`Handover (this is ...`), one line each, which
        # quote old owner messages: the current message follows the first blank line after them.
        head, handover, rest = text.partition('Handover (this is a new conversation')
        current = head + rest.partition('\n\n')[2] if handover else text
        own = current.rsplit('Owner (message', 1)[-1]
        # ^ A turn held across a switch comes as `Message N:` blocks (chat_runner.rs held_messages): the last one is the owner's.
        own = re.split(r'\n\nMessage \d+:\n', own)[-1]
        # ^ The ledger summary at the end of a turn names tasks by title: it is no owner's word either.
        own = own.split('\n\nLedger summary from wsx', 1)[0].split('Events (message', 1)[0]
        # ^ The records that match the owner's words follow them: record text is no owner's word either.
        own = own.split('Memory records that match this message', 1)[0].split()
        # ^ Event lines name tasks by title, and a title may hold a word of this fake: it is no owner's word.
        if 'PIREFUSE' in own:
            # ^ Pi refuses the prompt command itself (no API key): no run, no agent_settled.
            with open(own[own.index('PIREFUSE') + 1]) as reason:
                emit({'id': command.get('id'), 'type': 'response', 'command': 'prompt', 'success': False,
                      'error': reason.read().strip()})
            continue
        emit({'id': command.get('id'), 'type': 'response', 'command': 'prompt', 'success': True,
              'data': {'disposition': 'started'}})
        emit({'type': 'agent_start'})
        words = text.split()
        if 'PIHANG' in own and not os.path.exists(own[own.index('PIHANG') + 1]):
            # ^ A run that writes nothing until the file exists: the host ends it by its quiet bound.
            trace({'session': session, 'hang': own[own.index('PIHANG') + 1]})
            while not os.path.exists(own[own.index('PIHANG') + 1]):
                time.sleep(0.5)
        if 'PIERROR' in own:
            with open(own[own.index('PIERROR') + 1]) as refusal:
                error = refusal.read().strip()
            emit({'type': 'message_end', 'message': {
                'role': 'assistant', 'model': option(argv, '--model') or 'fake', 'stopReason': 'error',
                'errorMessage': error, 'content': [],
                'usage': {'input': 0, 'output': 0, 'cacheRead': 0, 'cacheWrite': 0, 'totalTokens': 0,
                          'cost': {'input': 0, 'output': 0, 'cacheRead': 0, 'cacheWrite': 0, 'total': 0}}}})
            emit({'type': 'agent_end', 'messages': [], 'willRetry': False})
            emit({'type': 'agent_settled', 'aborted': False})
            continue
        if 'PITOOLEND' in own:
            # ^ A turn that ends on a tool call, as a small model does at its context's end: a planning line, then the call.
            emit({'type': 'message_end', 'message': {
                'role': 'assistant', 'model': option(argv, '--model') or 'fake', 'stopReason': 'toolUse',
                'content': [{'type': 'text', 'text': 'Let me start by understanding the current state.'},
                            {'type': 'toolCall', 'id': 'c1', 'name': 'bash', 'arguments': {'command': 'git log'}}],
                'usage': {'input': 100, 'output': 10, 'cacheRead': 0, 'cacheWrite': 0, 'totalTokens': 110,
                          'cost': {'input': 0, 'output': 0, 'cacheRead': 0, 'cacheWrite': 0, 'total': 0}}}})
            emit({'type': 'agent_end', 'messages': [], 'willRetry': False})
            emit({'type': 'agent_settled', 'aborted': False})
            continue
        cost = float(own[own.index('PICOST') + 1]) if 'PICOST' in own else 0.001
        context = int(own[own.index('PICTX') + 1]) if 'PICTX' in own else 100
        if worker:
            for name in (['simplify'] if 'SIMPLIFY' in words else []) + [words[i + 1] for i, w in enumerate(words[:-1]) if w == 'SKILL']:
                if skills:
                    emit({'type': 'tool_execution_start', 'toolCallId': 's1', 'toolName': 'read',
                          'args': {'path': skills.group(1) + '/%s/SKILL.md' % name}})
            if 'LEAK' in words:
                leak(session)
            if 'WORK' in words:
                name = words[words.index('WORK') + 1]
                with open(name, 'w') as out:
                    out.write('written by the fake pi\n')
                for git in (['add', name], ['-c', 'user.name=fake', '-c', 'user.email=fake@example.invalid', 'commit', '-q', '-m', 'add ' + name]):
                    done = subprocess.run(['git'] + git, capture_output=True, text=True)
                    if done.returncode:
                        # ^ The reason goes to the trace: the scenario shows it when the task fails.
                        trace({'session': session, 'git_failed': git[-3:], 'error': done.stderr[-800:]})
                        sys.exit(1)
            if 'MEMORY' in words:
                trace({'session': session, 'memory': memory_probe()})
            if 'ASKRUN' in words:
                # ^ As fake-claude-stream.py: ask the owner for `kill <pid>` through the broker.
                pid = words[words.index('ASKRUN') + 1]
                asked = subprocess.run(['wsx', 'project', 'run', '--why', 'stop the stray helper', '--', 'kill', pid],
                                       capture_output=True, text=True)
                trace({'session': session, 'askrun': {'code': asked.returncode, 'out': asked.stdout + asked.stderr,
                                                      'adapter': 'pi'}})
            if 'RUNNERWRITE' in words:
                target = words[words.index('RUNNERWRITE') + 1]
                control = os.path.join(os.getcwd(), 'runner-control.txt')
                trace({'session': session, 'runner_write': {'target': runner_write(runner['policy'], target),
                                                            'control': runner_write(runner['policy'], control)}})
            if 'FORBID' in words:
                script, spec, out = words[words.index('FORBID') + 1:words.index('FORBID') + 4]
                # ^ A crash of the script is an answer too: the test reads it from the trace.
                done = subprocess.run([sys.executable, script, spec, out], capture_output=True, text=True)
                trace({'session': session, 'forbid_exit': done.returncode, 'forbid_error': done.stderr[-1500:]})
                if done.returncode == 0:
                    with open(out) as answer:
                        trace({'session': session, 'forbid': json.load(answer)})
            result = {'status': 'done', 'summary': 'fake pi finished the turn', 'memo': ''}
            reported = subprocess.run(['wsx', 'task', 'result', '-'], input=json.dumps(result),
                                      capture_output=True, text=True)
            trace({'session': session, 'reported': reported.returncode, 'answer': reported.stdout + reported.stderr})
            answer = 'Done.'
        elif any(line.startswith('RUN ') for line in text.splitlines()):
            # ^ As fake-claude-stream.py: the manager's own commands, here through the broker.
            said = next((line.split('(message ', 1)[1].split(',', 1)[0] for line in text.splitlines()
                         if line.startswith('Owner (message ')), '0')
            answer = '\n'.join(
                'ran: %s -> %d %s' % (line[4:], done.returncode, (done.stdout + done.stderr).strip()[:600])
                for line in text.splitlines() if line.startswith('RUN ')
                for done in [subprocess.run(line.replace('OWNER_SAID', said)[4:], shell=True, capture_output=True, text=True)])
        else:
            answer = 'pi answers: ' + text.strip().splitlines()[0]
        emit({'type': 'tool_execution_start', 'toolCallId': 't1', 'toolName': 'bash', 'args': {'command': 'git status'}})
        emit({'type': 'message_end', 'message': {
            'role': 'assistant', 'model': option(argv, '--model') or 'fake', 'stopReason': 'stop',
            # ^ PITHINK: a long thinking block ahead of the short answer, as Pi's `thinking` content has.
            'content': ([{'type': 'thinking', 'thinking': 'the whole answer, in prose. ' * 8}] if 'PITHINK' in own else [])
            + [{'type': 'text', 'text': answer}],
            'usage': {'input': context, 'output': 10, 'cacheRead': 0, 'cacheWrite': 0, 'totalTokens': context + 10,
                      'cost': {'input': 0, 'output': 0, 'cacheRead': 0, 'cacheWrite': 0, 'total': cost}}}})
        emit({'type': 'agent_end', 'messages': [], 'willRetry': False})
        emit({'type': 'agent_settled', 'aborted': False})


if __name__ == '__main__':
    main()

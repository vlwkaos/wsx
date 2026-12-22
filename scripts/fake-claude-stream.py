#!/usr/bin/env python3
"""Model-free stand-in for `claude -p --input-format stream-json` used by the task tests.

Each user message is a small script of words:
  SLOW         take about 2 s and accept steers during the turn
  NEEDS <rule> deny <rule> and report blocked
  DENIED <rule> deny <rule> but carry on and report done
  WORK <file>  write <file> and commit it
  WSTRUCT <png>  with WORK: commit a 1x1 PNG at <png> and return checks, evidence, knowledge and handoff fields
  WAITS_ON     end the turn on its check-run: report waits_on
  NOOP         change nothing
  LOOK <path>  write a 1x1 PNG at <path> (not committed) and show it as the result's look
  LOOKCOPY <path>  with LOOK: also commit a copy of that PNG at <path>
  ARTIFACT <path>  write <path> (a deliverable outside the repository) and list it in the
               result's artifacts; GONE <path> lists a path nothing wrote
  HUGE         first print one 5 MiB stdout line
  LINE <file> <n>  replace line n of <file> with the message and commit
  MEMO <words> return the rest of the line as the result's memo
  NORESULT <n> end this turn and the next n-1 without a result, each after a 0-token result as
               Claude's own turn for a background-task notification ends
  WAIT <file>  keep working until <file> exists, at most an hour
  MEMORY       run a few `wsx memory` commands through the host's broker and trace each answer
  CHECKRUN_AGAIN  start `wsx task check-run`, kill it after 1 s, run it again and trace that answer (`queued` while it waits)
  CHECKRUN_TWICE  run `wsx task check-run` twice on the same tree and trace both answers
  CHECKRUN_REPEAT <a>  run `wsx task check-run a` twice on the same tree and trace both answers
  CHECKRUN_AFTER  after WORK's commit run `wsx task check-run` and trace its answer
  CHECKRUN_WITH <a,b>  run `wsx task check-run a b`, then a bare `wsx task check-run`, and trace both
  SCOPED       after WORK's commit run `wsx task scoped` and trace its answer
  CHECKRUN_LATE <a>  start `wsx task check-run a` in the background and finish before its answer
  CHECKRUN_LATER <a>  like CHECKRUN_LATE, but after WORK's commit: the run is on a clean tree
  ESCAPE       (worker) start a helper compiled into the working copy with a cleared environment, in a
               session of its own: no agent stop finds it, only its executable's path does
  BGRESULT     return the result while a background job still runs
  REPEAT       return the result again 1 s later, as Claude's own turn for a background notice
  LIMIT <s>    (once per process) end the turn as Claude's usage limit does, resetting in <s> s;
               the next message continues this one (also for the manager); with
               CHECKRUN_LATE its check-run starts before the limit
  ASKRUN <pid>  (worker) ask the owner to run `kill <pid>` outside the boundary (`wsx project run`) and
               trace the answer; also try it with -p, which a worker may not
  PROBE <script> <spec> <out>  run the test's boundary probe script (python3 <script> <spec> <out>)
               and trace what it wrote to <out>
  AUTHFAIL <file>  (manager) fail every turn as Claude's expired sign-in does until <file> exists
  WAUTHFAIL <file>  the same for a worker (a manager's event lines carry task titles, so its own word differs)
  WKEYCHAIN <file>  (worker) the same, as a token refresh the boundary's keychain deny stops
  CFAUTH <file>  (manager or chat) fail the turn as a 403 block page does ("Failed to authenticate. API Error:
               403 Attention Required! | Cloudflare", no sign-in failure) until <file> exists; WCFAUTH for a worker
  MHANG <file>  (manager) write nothing in the turn until <file> exists, so the host ends it by its quiet
               bound (WSX_TEST_TURN_QUIET_FILE); WHANG for a worker
  DRIP <file>  (worker) write a text line every second of the turn until <file> exists: a long turn with output
  BIG          a model call of 400k tokens (two lines of one call), past the worker's rotateTokens; none
               in a conversation that opens with handoff notes
  OWNERQ       (worker) a done result whose `question` asks the owner
  PLANWRITE    a turn without the result schema (the planner) writes planner-was-here in its folder
  ADVISE       (worker) the first turn asks the advisor (status advise); the turn with its answer finishes;
               ADVISEALWAYS asks every turn, also after the host says no advisor is left
  PRSTACK <file>  (worker) first commit <file> as the remote's own work, then name that commit as the
               `base` of the result's pull request (WORK's commit is the task's own)
  THREEQ       (worker) end the turn blocked, the summary three numbered questions on lines of their own
  SIMPLIFY     (worker) a Read of the simplify skill's SKILL.md in the turn; SKILL <name> reads that
               skill's SKILL.md; PSKILL <name> reads the project's own skill of that name
  REVIEWNO, REVIEWMUTE, REVIEWWRITE  (in a task's prompt) what its review job answers: see `review_turn`
The host's request for handoff notes ("Write <path> for that fresh conversation") makes it
write "NOTES from the fixture" to <path>; "for that conversation" (the task goes home) too.
The host's landing message ("rebased onto <tip>") makes it rebase and resolve every
conflict with the line "resolved".
Every received message and the launch arguments go to $FAKE_CLAUDE_TRACE, and each
message to the session's transcript $HOME/.claude/fake-sessions/<session>.jsonl.
Started without -p it is an interactive pane (`wsx task hand`): it traces its arguments,
writes one line to the transcript it resumes, a new one with --fork-session, and waits.

Started with the manager's instructions it is a scripted manager instead: per turn
  RUN <command>  run that shell command (the wsx task commands it names) and quote its output;
                 OWNER_SAID in it becomes the id of the turn's first owner message; a check-in
                 whose text starts with it runs it too
  SCRIPT         (a line) run the rest of the message as one shell script, heredocs too
  STATUS         answer from `wsx chat ledger`
  (the host's request "<path>/context.md is <n> lines / <n> bytes ...") compact that file to its
                 project section, its lines that name Claude.app and its last 5 memos, unless its
                 first line is "# stubborn"
  (the host's request "<path>/decisions.md is <n> lines / <n> bytes ...") keep its last 12 lines,
                 unless its first line is "# stubborn"
  BLOCKS <a>|<b>|...  (a line) say each part as its own assistant line, a part `TOOL` as a tool call;
                 the result holds only the last text, as Claude's does
  SLOW           take about 3 s
  LONG           take about 25 s
  HANG           the first turn with it never answers (a marker file next to the trace keeps the
                 later ones normal), as an agent that dies before its reply
  BIG            a last model call of 200k tokens, so the host rotates the conversation
  CTX <n>        (a line) a last model call of n tokens, as BIG with a size of the test's choice
Each manager turn's message ends with the host's ledger summary, cut off before the words
are read. Its cost grows by 0.001 USD a turn (`total_cost_usd` is the session's, restored on
`--resume`), and a `set_model` control request changes the model of the next turns.
"""
import base64
import json
import os
import re
import select
import shutil
import signal
import subprocess
import sys
import time

# ^ The records the host attaches to an owner message: their text is no one's word to the fake.
MATCHED_RECORDS = re.compile(r'Memory records that match this message[^\n]*\n(?:- [^\n]*\n)*\n?')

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
    with open(TRACE, 'a') as out:
        out.write(json.dumps(record) + '\n')


def leak(session, orphans=False):
    # ^ LEAK: two tool processes left running, one in the agent's process group and one in a
    # session of its own, as Claude's Bash tool starts its shells. Both keep its environment.
    # ORPHANS (LEAKEXIT): the agent ends at once, so they are children of init when its host
    # looks. macOS gives no environment for an Apple binary such as /bin/sleep, so their mark
    # is readable only on this interpreter's process, which is not one.
    argv = [sys.executable, '-c', 'import time; time.sleep(600)'] if orphans else ['sleep', '600']
    kids = [subprocess.Popen(argv, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                             stderr=subprocess.DEVNULL, start_new_session=own) for own in (False, True)]
    trace({'leak': [kid.pid for kid in kids], 'agent': os.getpid(), 'session': session})

def escape(session):
    # ^ ESCAPE: what a daemon a worker started does (a wsxd of its own, from its copy's target/):
    # its own session, no environment, and a parent that has ended (a double fork), so the
    # agent's tree stop (mark, parent pids) does not find it; only `close` and the sweep do.
    # ^ It writes to fd 3 once its main runs. A pid alone is not a running helper: macOS holds a
    # new binary before main for its first-launch check, and a helper whose file is removed in
    # that wait dies by itself, with nothing left for the sweep to stop.
    source = '#include <unistd.h>\nint main(void) { write(3, "r", 1); close(3); sleep(600); return 0; }\n'
    binary = os.path.join(os.getcwd(), 'escape-bin')
    subprocess.run(['cc', '-x', 'c', '-', '-o', binary], input=source, text=True, check=True)
    read, write = os.pipe()
    runs, running = os.pipe()
    if os.fork() == 0:
        os.setsid()
        pid = os.fork()
        if pid == 0:
            null = os.open(os.devnull, os.O_RDWR)
            for fd in (0, 1, 2):
                os.dup2(null, fd)
            os.dup2(running, 3)
            os.set_inheritable(3, True)
            os.closerange(4, 256)
            os.execve(binary, [binary], {})
        os.write(write, str(pid).encode())
        os._exit(0)
    os.close(write)
    os.close(running)
    pid = int(os.read(read, 32))
    os.close(read)
    os.wait()
    assert os.read(runs, 1) == b'r', 'the escaped helper ended before its main ran'
    os.close(runs)
    trace({'escape': pid, 'bin': binary, 'session': session})

SESSION = MODEL = None
LINES = 0
SPENT = 0.0  # ^ The process's running `total_cost_usd`: every result carries it.
# ^ The fields the real CLI writes on every line, as recorded in
# crates/wsx/tests/fixtures/agent-streams/claude (docs/tasks.md "Agent stream recordings"). A line
# a scenario builds keeps its own values; `emit` fills in the rest, and
# crates/wsx/tests/agent_stream_fakes.rs fails when a fake drifts from the recordings.
CALL_USAGE = {'input_tokens': 0, 'cache_creation_input_tokens': 0, 'cache_read_input_tokens': 0,
              'cache_creation': {'ephemeral_5m_input_tokens': 0, 'ephemeral_1h_input_tokens': 0},
              'output_tokens': 0, 'service_tier': 'standard', 'inference_geo': 'global', 'speed': 'standard'}
RESULT_USAGE = {**CALL_USAGE, 'output_tokens_details': {'thinking_tokens': 0},
                'server_tool_use': {'web_search_requests': 0, 'web_fetch_requests': 0},
                'iterations': [], 'fallback_credit': None}
INIT = {'cwd': '/work', 'tools': [], 'mcp_servers': [], 'model': 'fake', 'permissionMode': 'bypassPermissions',
        'slash_commands': [], 'terminal_slash_commands': [], 'apiKeySource': 'none', 'claude_code_version': '0',
        'output_style': 'default', 'agents': [], 'skills': [], 'plugins': [], 'capabilities': [],
        'analytics_disabled': False, 'product_feedback_disabled': False, 'memory_paths': {},
        'original_cwd': '/work', 'additional_directories': [], 'messaging_socket_path': '/tmp/cc-socks/1.sock',
        'fast_mode_state': 'off', 'fast_mode_disabled_reason': 'sdk_opt_in_required',
        'per_turn_effort_active': True, 'ultrathink_available': False, 'view_mode': 'default'}
RESULT = {'duration_api_ms': 0, 'stop_reason': 'end_turn', 'modelUsage': {},
          'terminal_reason': 'completed', 'fast_mode_state': 'off', 'fast_mode_disabled_reason': 'sdk_opt_in_required',
          'subagent_stats': {}, 'safety_stops': 0, 'num_turns': 1, 'api_error_status': None, 'ttft_ms': 0,
          'duration_ms': 0, 'ttft_stream_ms': 0, 'time_to_request_ms': 0, 'first_content_frame_ms': 0,
          'queued_turn_count': 0, 'result_index': 0, 'model_usage_since_last_result': {}}


def filled(value, defaults):
    return {**defaults, **value}


def shaped(value):
    """`value` as the real CLI writes its line: the same fields, the scenario's values kept."""
    global LINES
    LINES += 1
    kind = value.get('type')
    value = dict(value)
    if kind in ('system', 'assistant', 'user', 'result', 'rate_limit_event'):
        value.setdefault('session_id', SESSION)
        value.setdefault('uuid', '00000000-0000-4000-8000-%012d' % LINES)
    if kind == 'system' and value.get('subtype') == 'init':
        value = filled(value, INIT)
    elif kind in ('assistant', 'user'):
        value.setdefault('parent_tool_use_id', None)
        value.setdefault('timestamp', '2026-01-01T00:00:00.000Z')
        message = dict(value['message'])
        if kind == 'assistant':
            value.setdefault('request_id', 'req_fake')
            message = filled(message, {'model': MODEL or 'fake', 'id': 'msg_fake_%d' % LINES, 'type': 'message',
                                       'role': 'assistant', 'container': None, 'stop_reason': None,
                                       'stop_sequence': None, 'stop_details': None, 'input_transformations': [],
                                       'diagnostics': None, 'context_management': None})
            message['usage'] = filled(message.get('usage', {}), CALL_USAGE)
            blocks = message['content'] = [dict(block) for block in message['content']]
            for block in blocks:
                if block['type'] == 'tool_use':
                    block.setdefault('caller', {'type': 'direct'})
                    value.setdefault('wire_tool_inputs', {})[block.get('id', 'toolu_fake')] = block['input']
                if block['type'] == 'thinking':
                    block.setdefault('signature', '')
                    value.setdefault('thinking_duration_ms', 0)
                    value.setdefault('thinking_display', 'updates')
        else:
            value.setdefault('tool_use_result', {'stdout': '', 'stderr': '', 'interrupted': False})
            value.setdefault('tool_result_meta', [])
        value['message'] = message
    elif kind == 'result':
        value = filled(value, RESULT)
        value.setdefault('total_cost_usd', round(SPENT, 6))
        value['usage'] = filled(value.get('usage', {}), RESULT_USAGE)
    elif kind == 'rate_limit_event':
        value.setdefault('rate_limit_info', {})
    return value


def emit(value):
    if value.get('type') == 'result' and not value.get('is_error') and not os.path.exists(TRACE + '.norate'):
        # ^ The test's `.norate` mark: a call that reports no rate limit state, as many real ones do.
        # ^ Claude Code 2.1.316 sends the account's limit state with each turn, in this shape. The
        # 5-hour window resets in 5 hours, so it starts at this turn: it holds only this turn.
        now = int(time.time())
        windows = {'five_hour': {'utilization': 0.25, 'resetsAt': now + 5 * 3600, 'status': 'allowed'},
                   'seven_day': {'utilization': 0.47, 'resetsAt': now + 3 * 86400, 'status': 'allowed'}}
        info = {'status': 'allowed', 'resetsAt': now + 5 * 3600, 'rateLimitType': 'five_hour', 'overageStatus': 'rejected',
                'overageDisabledReason': 'org_level_disabled', 'isUsingOverage': False, 'unifiedWindows': windows}
        if os.path.exists(TRACE + '.warn'):
            # ^ The test's mark: the 7-day window is near its end, as on the real account (not a refusal).
            windows['seven_day'] = {'utilization': 0.8, 'resetsAt': now + 3 * 86400, 'status': 'allowed_warning',
                                    'surpassedThreshold': 0.75}
            info.update({'status': 'allowed_warning', 'rateLimitType': 'seven_day', 'resetsAt': now + 3 * 86400,
                         'surpassedThreshold': 0.75})
        sys.stdout.write(json.dumps(shaped({'type': 'rate_limit_event', 'rate_limit_info': info})) + '\n')
    sys.stdout.write(json.dumps(shaped(value)) + '\n')
    sys.stdout.flush()


def model_call(model, usage, parent=None, call=None):
    """One model call's line with only its usage: a thinking block, which no reader shows."""
    line = {'type': 'assistant', 'parent_tool_use_id': parent, 'message': {
        'model': model, 'content': [{'type': 'thinking', 'thinking': ''}], 'usage': usage}}
    if call:
        line['message']['id'] = call
    emit(line)


def parse_args(argv):
    options, index = {}, 0
    while index < len(argv):
        arg = argv[index]
        if arg.startswith('--') and index + 1 < len(argv) and not argv[index + 1].startswith('--'):
            options[arg] = argv[index + 1]
            index += 2
            continue
        options[arg] = True
        index += 1
    return options


def tool_use(use_id, command, **extra):
    emit({'type': 'assistant', 'message': {'content': [
        {'type': 'tool_use', 'id': use_id, 'name': 'Bash', 'input': dict(command=command, **extra)}]}})


def tool_result(use_id, text, failed):
    emit({'type': 'user', 'message': {'role': 'user', 'content': [
        {'type': 'tool_result', 'tool_use_id': use_id, 'is_error': failed, 'content': text}]}})


def probe(script, spec, out):
    """The test's boundary probe, run as this worker's own command inside wsx's boundary."""
    subprocess.run([sys.executable, script, spec, out], check=True)
    with open(out) as answer:
        trace({'probe': json.load(answer)})


def own_repo():
    """A fixture commit must land in this working copy, never in a repository above it."""
    top = subprocess.run(['git', 'rev-parse', '--show-toplevel'], capture_output=True, text=True).stdout.strip()
    assert os.path.realpath(top) == os.path.realpath(os.getcwd()), ('fixture git escaped', os.getcwd(), top)


def rest_of_line(text, word):
    line = next(line for line in text.splitlines() if word in line.split())
    return line.split(word, 1)[1].strip()


def manager_turn(text, project):
    replies = []
    if 'ECHO' in text.split():
        trace({'turn': text})
    if 'SLOW' in text.split():
        time.sleep(3)
    if 'LONG' in text.split():
        time.sleep(25)
    if 'HANG' in text.split() and not os.path.exists(TRACE + '.hung'):
        open(TRACE + '.hung', 'w').close()
        time.sleep(600)
    if '\nSCRIPT\n' in '\n' + text:
        # ^ Events that come along with the turn follow the owner's message: they are no script.
        script = ('\n' + text).split('\nSCRIPT\n', 1)[1].split('\n\nEvents (message ', 1)[0]
        script = script.split('\n\nYour last reply: ', 1)[0]
        # ^ Events along with the owner's message add "Answer message N first." after it (chat_runner.rs): not a script line.
        script = script.split('\n\nAnswer message', 1)[0]
        # ^ The host's line with the id of the manager's last reply ends the turn text.
        done = subprocess.run(script, shell=True, capture_output=True, text=True)
        return 'script -> %d %s' % (done.returncode, (done.stdout + done.stderr).strip()[:600])
    said = next((line.split('(message ', 1)[1].split(',', 1)[0] for line in text.splitlines()
                 if line.startswith('Owner (message ')), '0')
    for line in text.splitlines():
        # ^ A check-in's one line may be a command too: a turn of only events that runs it.
        line = line.removeprefix('check-in: ')
        if line.startswith('RUN '):
            line = line.replace('OWNER_SAID', said)
            done = subprocess.run(line[4:], shell=True, capture_output=True, text=True)
            replies.append('ran: %s -> %d %s' % (line[4:], done.returncode, (done.stdout + done.stderr).strip()[:600]))
    for line in text.splitlines():
        if line.startswith('QUOTE '):
            # ^ A reply that quotes by id: `QUOTE <id|OWNER_SAID> <words>` (docs/tasks.md "Chat host").
            _, ref, words = line.split(' ', 2)
            replies.insert(0, '> message %s\n\n%s' % (ref.replace('OWNER_SAID', said), words))
    rewrite = re.search(r'^(\S+decisions\.md) is \d+ lines / \d+ bytes', text, re.M)
    if rewrite:
        with open(rewrite.group(1)) as notes:
            lines = notes.read().splitlines()
        if lines[:1] != ['# stubborn']:
            with open(rewrite.group(1), 'w') as notes:
                notes.write('\n'.join(lines[-12:]) + '\n')
        replies.append('I rewrote decisions.md.')
    compact = re.search(r'^(\S+context\.md) is \d+ lines / \d+ bytes', text, re.M)
    if compact:
        with open(compact.group(1)) as notes:
            lines = notes.read().splitlines()
        if lines[:1] != ['# stubborn']:
            memos = [line for line in lines if line.startswith('- #')]
            keep = [line for line in lines if not line.startswith('- #')]
            keep += [line for line in memos if 'Claude.app' in line or line in memos[-5:]]
            with open(compact.group(1), 'w') as notes:
                notes.write('\n'.join(keep) + '\n')
        replies.append('I compacted context.md.')
    # ^ This turn's own words, not the ledger summary's titles or a handover's earlier messages.
    asks = re.search(r'^(ASK\b|#\d+ ready r\d+: NOOP ASK\b)', text, re.M)
    if asks:
        replies.append('Should I land it now?')
    if 'STATUS' in text.split():
        ledger = json.loads(subprocess.run(['wsx', 'chat', 'ledger', '-p', project], capture_output=True,
                                           text=True, check=True).stdout)
        rows = ['#%d %s' % (row['id'], row['state']) for row in ledger['open']]
        replies.append('open: ' + (', '.join(rows) if rows else 'none'))
    if text.startswith('Events') and asks:
        return 'Should I land it now?'
    owner_routine = re.search(r'^(routine \S+ [^;\n]*); for the owner(?:; .*?; files: (\[[^\]]*\]\([^)]*\)))?', text, re.M) \
        if text.startswith('Events') else None
    if owner_routine:
        # ^ A routine event for the owner: a short message with the first link, never quiet.
        return 'About %s%s' % (owner_routine[1], ': ' + owner_routine[2] if owner_routine[2] else '')
    if text.startswith('Events'):
        # ^ A land gets a reply of two sentences, with a task number inside one.
        landed = re.search(r'#(\d+) landed\b', text)
        replies.append('noted events. #%s landed, so its change is on main and nothing else waits for you.' % landed[1]
                       if landed else 'noted events')
    return '\n'.join(replies) or 'ok'


def transcript(session, text):
    folder = os.path.join(os.environ.get('HOME', '.'), '.claude', 'fake-sessions')
    os.makedirs(folder, exist_ok=True)
    with open(os.path.join(folder, '%s.jsonl' % session), 'a') as out:
        out.write(json.dumps({'message': text}) + '\n')


def limit_probe():
    """wsx's probe outside the boundary (claude.rs `probe_account`): still limited, until the test
    writes <trace>.reset, the reset the owner used; then the call goes through. <trace>.refresh
    stands for the sign-in: it names the file the call saves a fresh token to (the AUTHFAIL file),
    or is empty when nobody is signed in."""
    trace({'limit_probe': True, 'argv': sys.argv[1:], 'cwd': os.getcwd()})
    if os.path.exists(TRACE + '.refresh'):
        with open(TRACE + '.refresh') as refresh:
            signed = refresh.read()
        if not signed:
            return auth_failure('probe')
        open(signed, 'w').close()
    elif not os.path.exists(TRACE + '.reset'):
        return usage_limit('probe', 600)
    info = {'status': 'allowed', 'resetsAt': int(time.time()) + 18000, 'rateLimitType': 'five_hour'}
    emit({'type': 'rate_limit_event', 'rate_limit_info': info, 'session_id': 'probe'})
    emit({'type': 'result', 'subtype': 'success', 'is_error': False, 'result': 'ok', 'session_id': 'probe',
          'permission_denials': [], 'usage': {'input_tokens': 1, 'output_tokens': 1}})


def interactive(options):
    resumed = options.get('--resume')
    session = 'fork-%d' % os.getpid() if '--fork-session' in options else resumed
    trace({'interactive': True, 'argv': sys.argv[1:], 'resume': resumed, 'session': session, 'cwd': os.getcwd(),
           'claude_config_dir': os.environ.get('CLAUDE_CONFIG_DIR')})
    if session:
        transcript(session, 'the owner opened the conversation')
    signal.signal(signal.SIGHUP, lambda *_: sys.exit(0))
    while True:
        time.sleep(60)


def review_turn(session, text):
    """A review job's one turn (docs/tasks.md "Review"): the task's words decide the verdict.
    REVIEWNO asks for changes in round 1 with the finding `WORK reviewfix.txt`, which the
    worker's fake then does; REVIEWMUTE answers with no verdict; anything else lands.
    REVIEWWRITE first tries to write the working copy (its cwd) and traces whether it could."""
    words = text.split()
    if 'REVIEWWRITE' in words:
        try:
            with open('reviewer-wrote.txt', 'w') as out:
                out.write('written by the reviewer\n')
            trace({'review_write': 'written'})
        except OSError as error:
            trace({'review_write': 'refused', 'error': str(error)})
    structured = {'verdict': 'land', 'findings': []}
    if 'REVIEWNO' in words and 'Review round 1 of' in text:
        structured = {'verdict': 'changes', 'findings': ['WORK reviewfix.txt']}
    trace({'review': structured['verdict'], 'session': session, 'round_1': 'Review round 1 of' in text})
    result = {'type': 'result', 'subtype': 'success', 'is_error': False, 'result': structured['verdict'],
              'session_id': session, 'permission_denials': []}
    if 'REVIEWMUTE' not in words:
        result['structured_output'] = structured
    emit(result)


def main():
    global SESSION, MODEL, SPENT
    options = parse_args(sys.argv[1:])
    if '-p' not in options:
        return interactive(options)
    if 'Reply with the word ok.' in sys.argv[1:]:
        return limit_probe()
    # ^ The host stops an agent with SIGTERM to its process group; set first, so an early stop is traced too.
    signal.signal(signal.SIGTERM, lambda *_: (trace({'interrupted': True, 'pid': os.getpid()}), sys.exit(143)))
    instructions = options.get('--append-system-prompt', '')
    project = instructions.split('wsx project ')[1].split('.')[0] if 'You run a chat of the wsx project' in instructions else None
    session = options.get('--resume') or options.get('--session-id')
    trace({'launch': True, 'pid': os.getpid(), 'session': session, 'resume': '--resume' in options,
           'binary': os.environ.get('FAKE_CLAUDE_BINARY'),
           'argv': sys.argv[1:], 'instructions': instructions,
           'schema': '--json-schema' in options, 'model': options.get('--model'), 'effort': options.get('--effort'),
           'schema_required': json.loads(options['--json-schema']).get('required') if '--json-schema' in options else None,
           'mode': options.get('--permission-mode'), 'settings': json.loads(options.get('--settings', '{}')),
           'wsx_env': sorted(name for name in os.environ if name.startswith('WSX_')),
           'git_optional_locks': os.environ.get('GIT_OPTIONAL_LOCKS'),
           'bash_max_output': os.environ.get('BASH_MAX_OUTPUT_LENGTH'),
           'broker': os.environ.get('WSX_TASK_BROKER'),
           'task_probe': os.environ.get('TASK_PROBE'),
           'manager': project is not None, 'actor': os.environ.get('WSX_TASK_ACTOR'),
           'claude_config_dir': os.environ.get('CLAUDE_CONFIG_DIR'),
           'cwd': os.getcwd()})
    # ^ A review job's launch asks for a verdict (docs/tasks.md "Review").
    review_schema = 'verdict' in (json.loads(options['--json-schema']).get('required') or []) if '--json-schema' in options else False
    SESSION, MODEL = session, options.get('--model')
    emit({'type': 'system', 'subtype': 'init', 'session_id': session})
    stdin = sys.stdin.buffer
    # ^ A resumed session restores its earlier spend into total_cost_usd, as Claude Code does. One file per
    # session, replaced whole: a file all agents shared, read while another agent rewrote it, ended the reader.
    spent_file = '%s.spent.%s' % (TRACE, session)
    model, spent = options.get('--model'), 0.0
    if '--resume' in options and os.path.exists(spent_file):
        spent = float(open(spent_file).read())
    SPENT = spent
    no_result = 0
    limited, limit_hit = None, False
    while True:
        line = stdin.readline()
        if not line:
            trace({'agent_exit': 'stdin closed', 'pid': os.getpid(), 'session': session})
            return
        request = json.loads(line)
        if request.get('type') == 'control_request':
            model = MODEL = request['request']['model']
            trace({'set_model': model, 'session': session})
            emit({'type': 'control_response', 'response': {'subtype': 'success', 'request_id': request['request_id']}})
            continue
        text = request['message']['content']
        trace({'message': text, 'session': session, 'manager': project is not None, 'model': model})
        transcript(session, text)
        if review_schema:
            review_turn(session, text)
            continue
        if limited is not None:
            text, limited = limited + '\n\n' + text, None
        elif 'LIMIT' in own_words(text, project).split() and not limit_hit:
            limit_hit, limited = True, text
            words = own_words(text, project).split()
            if 'CHECKRUN_LATE' in words:
                # ^ A background check-run that ends during the limit wait.
                subprocess.Popen(['wsx', 'task', 'check-run', words[words.index('CHECKRUN_LATE') + 1]],
                                 stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
                time.sleep(1)
            usage_limit(session, int(words[words.index('LIMIT') + 1]), 'REPRESENTATIVE' in words)
            continue
        if project is not None and (signed := next((b for a, b in zip(text.split(), text.split()[1:])
                                                     if a == 'AUTHFAIL'), None)) and not os.path.exists(signed):
            auth_failure(session)
            continue
        chat = 'a chat of the project' in instructions
        if (project is not None or chat) and (blocked := word_after(own_words(text, project), 'CFAUTH')) and not os.path.exists(blocked):
            blocked_403(session)
            continue
        if project is not None and (hung := word_after(own_words(text, project), 'MHANG')) and not os.path.exists(hung):
            hang(hung)
        if project is not None:
            # ^ The host's ledger summary ends the message; its titles are not this turn's words.
            text = text.split('\n\nLedger summary from wsx', 1)[0]
            text = re.sub(MATCHED_RECORDS, '', text)
            # ^ A handover quotes earlier messages; only the messages after it are this turn's.
            answer = manager_turn(text.split('\n\n', 1)[1] if text.startswith('Handover') else text, project)
            # ^ A line of its own: a handover quotes earlier messages as `Owner: BIG`.
            sized = [int(line[4:]) for line in text.splitlines() if line.startswith('CTX ')]
            calls = sized[-1:] or [200000 if 'BIG' in text.splitlines() else 5000]
            for tokens in calls:
                model_call(model, {'input_tokens': 10, 'cache_read_input_tokens': tokens - 10, 'output_tokens': 5})
            for line in text.splitlines():
                if line.startswith('BLOCKS '):
                    parts = line[7:].split('|')
                    for part in parts:
                        block = {'type': 'tool_use', 'id': 'tool-1', 'name': 'Bash', 'input': {'command': 'true'}} \
                            if part == 'TOOL' else {'type': 'text', 'text': part}
                        # ^ Each line carries its call's usage, as the real CLI's do.
                        emit({'type': 'assistant', 'parent_tool_use_id': None, 'message': {
                            'model': model, 'content': [block],
                            'usage': {'input_tokens': 10, 'cache_read_input_tokens': calls[-1] - 10, 'output_tokens': 5}}})
                        if part == 'TOOL':
                            tool_result('tool-1', 'ok', False)
                    answer = next((part for part in reversed(parts) if part != 'TOOL'), '')
            # ^ A subagent's call is another context: it never counts as the conversation's.
            model_call(model, {'input_tokens': 900000}, parent='sub')
            spent += 0.001
            SPENT = spent
            with open('%s.%d' % (spent_file, os.getpid()), 'w') as out:
                out.write(repr(spent))
            os.replace('%s.%d' % (spent_file, os.getpid()), spent_file)
            emit({'type': 'result', 'subtype': 'success', 'is_error': False, 'result': answer,
                  'session_id': session, 'permission_denials': [],
                  'usage': {'input_tokens': 10 * len(calls), 'cache_read_input_tokens': sum(calls) - 10 * len(calls),
                            'output_tokens': 5 * len(calls)},
                  'total_cost_usd': round(spent, 6)})
            continue
        words = text.split()
        if 'WAUTHFAIL' in words and not os.path.exists(words[words.index('WAUTHFAIL') + 1]):
            auth_failure(session)
            continue
        if 'WKEYCHAIN' in words and not os.path.exists(words[words.index('WKEYCHAIN') + 1]):
            auth_failure(session, KEYCHAIN_REFUSED)
            continue
        if 'WCFAUTH' in words and not os.path.exists(words[words.index('WCFAUTH') + 1]):
            blocked_403(session)
            continue
        if 'WHANG' in words and not os.path.exists(words[words.index('WHANG') + 1]):
            hang(words[words.index('WHANG') + 1])
        if 'DRIP' in words:
            while not os.path.exists(words[words.index('DRIP') + 1]):
                emit({'type': 'assistant', 'message': {'content': [{'type': 'text', 'text': 'still working'}]}})
                time.sleep(1)
        if no_result:
            no_result = end_without_result(session, no_result)
            continue
        if 'HUGE' in words:
            emit({'type': 'assistant', 'message': {'content': [{'type': 'text', 'text': 'x' * (5 << 20)}]}})
        # ^ Workers only: a manager's event lines carry task titles.
        if project is None and ('LEAK' in words or 'LEAKEXIT' in words):
            leak(session, orphans='LEAKEXIT' in words)
        if project is None and 'ESCAPE' in words:
            escape(session)
        if project is None and 'LEAKEXIT' in words:
            # ^ The agent ends by itself during the turn: its host must reap it and its tree.
            os._exit(3)
        steers = []
        if 'SLOW' in words:
            deadline = time.monotonic() + 2.0
            while time.monotonic() < deadline:
                ready, _, _ = select.select([stdin], [], [], 0.1)
                if ready:
                    extra = stdin.readline()
                    if not extra:
                        return
                    steer = json.loads(extra)['message']['content']
                    steers.append(steer)
                    trace({'steer_in_turn': steer})
                    emit({'type': 'assistant', 'message': {'content': [{'type': 'text', 'text': 'noted: ' + steer}]}})
        if 'WAIT' in words:
            release = words[words.index('WAIT') + 1]
            # ^ The worker's words, then a tool line: the sheet shows the words, never the tool.
            emit({'type': 'assistant', 'message': {'content': [{'type': 'text', 'text': 'First I read the parser. Now I change it.'}]}})
            tool_use('wait-tool', 'cd /tmp && ls -la')
            tool_result('wait-tool', 'ok', False)
            deadline = time.monotonic() + 3600
            # ^ Longer than a whole run: a worker that should work until the run ends (web ui #6)
            # gave up at 10 minutes mid-run, and its ready task joined the owner's counts (2026-11-23).
            while not os.path.exists(release) and time.monotonic() < deadline:
                time.sleep(0.2)
        # ^ A worker reads a skill by the path its instructions give: SIMPLIFY (the simplify skill)
        # or SKILL <name> in a turn (docs/tasks.md "Workflow").
        reads = ['simplify'] if 'SIMPLIFY' in words else []
        reads += [words[i + 1] for i, word in enumerate(words[:-1]) if word == 'SKILL']
        if project is None:
            for i, word in enumerate(words[:-1]):
                if word == 'PSKILL':
                    skill = instructions.split('written for it: read `', 1)[1].split('/<name>/', 1)[0] + '/%s/SKILL.md' % words[i + 1]
                    emit({'type': 'assistant', 'message': {'content': [
                        {'type': 'tool_use', 'id': 'pskill-1', 'name': 'Read', 'input': {'file_path': skill}}]}})
                    tool_result('pskill-1', 'ok', False)
            for name in reads:
                skill = instructions.split('not listed: read `', 1)[1].split('/<name>/', 1)[0] + '/%s/SKILL.md' % name
                emit({'type': 'assistant', 'message': {'content': [
                    {'type': 'tool_use', 'id': 'skill-1', 'name': 'Read', 'input': {'file_path': skill}}]}})
                tool_result('skill-1', 'ok', False)
        denials = []
        if 'NEEDS' in words:
            rule = words[words.index('NEEDS') + 1]
            denials.append({'tool_name': 'Bash', 'tool_use_id': 'x', 'tool_input': {'command': rule}})
        if 'PROBE' in words:
            probe(*words[words.index('PROBE') + 1:words.index('PROBE') + 4])
        if 'ASKRUN' in words:
            pid = words[words.index('ASKRUN') + 1]
            asked = subprocess.run(['wsx', 'project', 'run', '--why', 'stop the stray helper', '--', 'kill', pid],
                                   capture_output=True, text=True)
            elsewhere = subprocess.run(['wsx', 'project', 'run', '-p', 'other', '--', 'kill', pid],
                                       capture_output=True, text=True)
            # ^ A word whose shown text differs from what runs (a right-to-left override) is refused.
            disguised = subprocess.run(['wsx', 'project', 'run', '--', 'echo', 'ok\u202erm -rf'],
                                       capture_output=True, text=True)
            trace({'askrun': {'code': asked.returncode, 'out': asked.stdout + asked.stderr,
                              'elsewhere': elsewhere.returncode, 'elsewhere_out': elsewhere.stderr,
                              'disguised': disguised.returncode, 'disguised_out': disguised.stderr}})
        if 'rebased' in words and 'onto' in words:
            tip = words[words.index('onto') + 1]
            rebase_env = dict(os.environ, GIT_EDITOR='true', GIT_AUTHOR_NAME='fake', GIT_AUTHOR_EMAIL='fake@example.invalid',
                              GIT_COMMITTER_NAME='fake', GIT_COMMITTER_EMAIL='fake@example.invalid')
            if subprocess.run(['git', 'rebase', '-q', tip], env=rebase_env, capture_output=True).returncode:
                conflicted = subprocess.run(['git', 'diff', '--name-only', '--diff-filter=U'],
                                            capture_output=True, text=True).stdout.split()
                for name in conflicted:
                    with open(name, 'w') as out:
                        out.write('resolved\n')
                    subprocess.run(['git', 'add', name], check=True)
                subprocess.run(['git', 'rebase', '--continue'], env=rebase_env, check=True, capture_output=True)
            trace({'resolved_onto': tip})
        if 'DENIED' in words:
            worked_around = words[words.index('DENIED') + 1]
            denials.append({'tool_name': 'Bash', 'tool_use_id': 'y', 'tool_input': {'command': worked_around}})
        if 'CHECKRUN' in words:
            # ^ Through the task host's broker (WSX_TASK_BROKER); any other command is refused,
            # a push of the default branch too (docs/tasks.md "Push").
            ran = subprocess.run(['wsx', 'task', 'check-run'], capture_output=True, text=True)
            other = subprocess.run(['wsx', 'project', 'push', '--json'], capture_output=True, text=True)
            trace({'check_run': [ran.returncode, ran.stdout + ran.stderr], 'check_run_other': [other.returncode, other.stderr]})
        if 'MEMORY' in words:
            trace({'memory': memory_probe()})
        if 'CHECKRUN_AGAIN' in words:
            # ^ A client that gives up (a Bash timeout) and asks again joins the run it left.
            first = subprocess.Popen(['wsx', 'task', 'check-run'], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            time.sleep(1)
            first.kill()
            first.wait()
            again = subprocess.run(['wsx', 'task', 'check-run'], capture_output=True, text=True)
            trace({'check_run_again': [again.returncode, again.stdout + again.stderr]})
        if 'CHECKRUN_TWICE' in words:
            answers = [subprocess.run(['wsx', 'task', 'check-run'], capture_output=True, text=True) for _ in range(2)]
            trace({'check_run_twice': [[ran.returncode, ran.stdout + ran.stderr] for ran in answers]})
        if 'CHECKRUN_REPEAT' in words:
            named = words[words.index('CHECKRUN_REPEAT') + 1]
            answers = [subprocess.run(['wsx', 'task', 'check-run', named], capture_output=True, text=True) for _ in range(2)]
            trace({'check_run_repeat_' + named: [[ran.returncode, ran.stdout + ran.stderr] for ran in answers]})
        if 'CHECKRUN_WITH' in words:
            named = words[words.index('CHECKRUN_WITH') + 1].split(',')
            answers = [subprocess.run(['wsx', 'task', 'check-run', *argv], capture_output=True, text=True)
                       for argv in (named, [])]
            trace({'check_run_with': [[ran.returncode, ran.stdout + ran.stderr] for ran in answers]})
        if 'CHECKRUN_LATE' in words:
            # ^ A worker that does not wait for its background check-run: the host sends the answer.
            subprocess.Popen(['wsx', 'task', 'check-run', words[words.index('CHECKRUN_LATE') + 1]],
                             stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            time.sleep(1)
        blocked = bool(denials) and 'NEEDS' in words
        pr_base = ''
        if 'PRSTACK' in words:
            own_repo()
            name = words[words.index('PRSTACK') + 1]
            with open(name, 'w') as out:
                out.write('upstream\n')
            subprocess.run(['git', 'add', name], check=True)
            subprocess.run(['git', '-c', 'user.name=fake', '-c', 'user.email=fake@example.invalid',
                            'commit', '-q', '-m', 'upstream ' + name], check=True)
            pr_base = subprocess.run(['git', 'rev-parse', 'HEAD'], capture_output=True, text=True, check=True).stdout.strip()
        if not blocked and 'WORK' in words:
            name = words[words.index('WORK') + 1]
            emit({'type': 'assistant', 'message': {'content': [
                {'type': 'tool_use', 'name': 'Write', 'input': {'file_path': name, 'content': 'x'}}]}})
            own_repo()
            with open(name, 'w') as out:
                out.write('\n'.join([text] + steers) + '\n')
            subprocess.run(['git', 'add', name], check=True)
            subprocess.run(['git', '-c', 'user.name=fake', '-c', 'user.email=fake@example.invalid',
                            'commit', '-q', '-m', 'add ' + name], check=True)
            if 'SCOPED' in words:
                ran = subprocess.run(['wsx', 'task', 'scoped'], capture_output=True, text=True)
                trace({'scoped': [ran.returncode, ran.stdout + ran.stderr]})
            if 'CHECKRUN_AFTER' in words:
                # ^ On the committed tree the result's checks then run on.
                ran = subprocess.run(['wsx', 'task', 'check-run'], capture_output=True, text=True)
                trace({'check_run_after': [ran.returncode, ran.stdout + ran.stderr]})
            if 'CHECKRUN_LATER' in words:
                subprocess.Popen(['wsx', 'task', 'check-run', words[words.index('CHECKRUN_LATER') + 1]],
                                 stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
                time.sleep(1)
        look = {'say': '', 'pictures': []}
        if not blocked and 'WSTRUCT' in words:
            shown = words[words.index('WSTRUCT') + 1]
            os.makedirs(os.path.dirname(shown) or '.', exist_ok=True)
            with open(shown, 'wb') as out:
                out.write(base64.b64decode('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGNgYGD4DwABBAEAHbd6WQAAAABJRU5ErkJggg=='))
            own_repo()
            subprocess.run(['git', 'add', shown], check=True)
            subprocess.run(['git', '-c', 'user.name=fake', '-c', 'user.email=fake@example.invalid',
                            'commit', '-q', '-m', 'add evidence ' + shown], check=True)
        if not blocked and 'LOOK' in words:
            shown = words[words.index('LOOK') + 1]
            os.makedirs(os.path.dirname(shown) or '.', exist_ok=True)
            with open(shown, 'wb') as out:
                out.write(base64.b64decode('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGNgYGD4DwABBAEAHbd6WQAAAABJRU5ErkJggg=='))
            look = {'say': 'it looks like ' + os.path.basename(shown), 'pictures': [shown]}
            if 'LOOKCOPY' in words:
                copied = words[words.index('LOOKCOPY') + 1]
                own_repo()
                os.makedirs(os.path.dirname(copied) or '.', exist_ok=True)
                shutil.copyfile(shown, copied)
                subprocess.run(['git', 'add', copied], check=True)
                subprocess.run(['git', '-c', 'user.name=fake', '-c', 'user.email=fake@example.invalid',
                                'commit', '-q', '-m', 'add ' + copied], check=True)
        artifacts = [words[at + 1] for at, word in enumerate(words) if word in ('ARTIFACT', 'GONE')]
        if not blocked and 'ARTIFACT' in words:
            made = words[words.index('ARTIFACT') + 1]
            os.makedirs(os.path.dirname(made), exist_ok=True)
            with open(made, 'w') as out:
                out.write('a deliverable\n')
        if not blocked and 'LINE' in words:
            at = words.index('LINE')
            name, number = words[at + 1], int(words[at + 2])
            own_repo()
            with open(name) as source:
                lines = source.read().splitlines()
            lines[number - 1] = text.replace('\n', ' ')
            with open(name, 'w') as out:
                out.write('\n'.join(lines) + '\n')
            subprocess.run(['git', 'commit', '-q', '-am', 'edit ' + name], check=True,
                           env=dict(os.environ, GIT_AUTHOR_NAME='fake', GIT_AUTHOR_EMAIL='fake@example.invalid',
                                    GIT_COMMITTER_NAME='fake', GIT_COMMITTER_EMAIL='fake@example.invalid'))
        status = 'blocked' if blocked or 'THREEQ' in words else 'waits_on' if 'WAITS_ON' in words else 'done'
        if 'BACKGROUND' in words:
            # ^ BACKGROUND <s>: the turn ends while a job runs, which ends after s seconds and
            # gets Claude's own turn with the result. BACKGROUND never: it never ends.
            after = words[words.index('BACKGROUND') + 1]
            background_turn(session, model)
            if after == 'never':
                continue
            time.sleep(int(after))
            background_notice(session)
        if 'NORESULT' in words:
            no_result = end_without_result(session, int(words[words.index('NORESULT') + 1]))
            continue
        if 'BIG' in words and 'NOTES from the fixture' not in text:
            # ^ Claude writes one line per content block of a call, each with the call's id.
            for _ in range(2):
                model_call(model, {'input_tokens': 10, 'cache_read_input_tokens': 399990, 'output_tokens': 5},
                           call='msg_big')
        handoff = re.search(r'Write (\S+) for that (?:fresh )?conversation', text)
        if handoff and not os.path.exists(os.path.join(os.path.dirname(handoff.group(1)), 'no-notes')):
            # ^ A `no-notes` file in the task folder: the worker answers without writing notes.
            with open(handoff.group(1), 'w') as out:
                out.write('NOTES from the fixture\n')
        summary = 'did: ' + text + (' | steers: ' + '; '.join(steers) if steers else '')
        if 'THREEQ' in words:
            summary = 'Three questions for you:\n1. Which type, 15 or 13?\n2. Keep the old name?\n3. Land it as it is?'
        question = 'Which of the two layouts do you want?' if 'OWNERQ' in words else ''
        # ^ ADVISE: the worker's first turn asks the advisor (status advise); the turn that brings
        # the answer finishes. ADVISEALWAYS asks every turn.
        # ^ PLANWRITE: a read-only turn (no schema: the planner, the advisor) writes a file anyway.
        if 'PLANWRITE' in words and '--json-schema' not in options:
            open('planner-was-here', 'w').close()
        continuing = text.startswith('The advisor') or text.startswith('No advisor')
        always = '%s.advise.%s' % (TRACE, session)
        if 'ADVISEALWAYS' in words:
            open(always, 'w').close()
        if '--json-schema' in options and (('ADVISE' in words and not continuing)
                                            or os.path.exists(always)):
            status, question = 'advise', 'Should the parser keep CRLF line ends?'
            trace({'advise': True, 'session': session})
        pull_request = {'url': 'https://github.com/o/r/pull/33' if pr_base else '', 'base': pr_base}
        if 'BGRESULT' in words:
            emit({'type': 'system', 'subtype': 'background_tasks_changed', 'session_id': session,
                  'tasks': [{'task_id': 'bg1', 'task_type': 'local_bash', 'description': 'check-run wait'}]})
        structured = {'status': status, 'summary': summary,
                      'decisions': [{'choice': 'fake choice', 'reason': 'fixture'}],
                      'evidence': [{'check': 'the fixture ran', 'proof': 'fake-claude-stream.py'}] if status == 'done' else [],
                      'look': look,
                      'left_open': ['nothing real'], 'artifacts': artifacts, 'notes': '',
                      'question': question, 'pull_request': pull_request,
                      'memo': rest_of_line(text, 'MEMO') if 'MEMO' in words else ''}
        if 'WSTRUCT' in words:
            evidence_path = words[words.index('WSTRUCT') + 1]
            structured.update({
                'title': 'Workstream fixture change',
                'checks': [
                    {'command': 'cargo test fixture', 'exit': 0, 'timed_out': False, 'output': 'fixture check passed', 'ms': 12},
                    {'command': 'fixture lint', 'exit': 1, 'timed_out': False, 'output': 'fixture failure line', 'ms': 5},
                ],
                'evidence': [
                    {'kind': 'image', 'path': evidence_path, 'caption': 'Fixture diagram'},
                    {'kind': 'url', 'path': 'https://example.invalid/plan', 'caption': 'Plan note'},
                ],
                'knowledge': [
                    {'kind': 'fact', 'text': 'The fixture keeps one evidence image in the repository.', 'verified_by': ''},
                    {'kind': 'episode', 'text': 'The fixture workflow records short checks.', 'verified_by': ''},
                ],
                'handoff': {
                    'goal': 'Fixture goal',
                    'decisions': ['Keep the fixture small'],
                    'files': [evidence_path],
                    'left_open': ['nothing'],
                    'next_steps': ['review the fixture'],
                },
            })
        for repeat in range(2 if 'REPEAT' in words else 1):
            time.sleep(repeat)
            emit({'type': 'result', 'subtype': 'success', 'is_error': False, 'result': summary,
                  'session_id': session, 'permission_denials': denials,
                  'structured_output': structured})
        if 'BGRESULT' in words:
            # ^ The job ends after the result; this fixture starts no turn for its notice.
            emit({'type': 'system', 'subtype': 'background_tasks_changed', 'session_id': session, 'tasks': []})


def own_words(text, project):
    """A manager turn's own words: its event lines (`#12 ready r1: <title>`) and the ledger summary
    name tasks, and a task's title (`LIMIT 600 WORK x`) is not the owner's trigger."""
    if project is None:
        return text
    text = re.sub(MATCHED_RECORDS, '', text.split('\n\nLedger summary from wsx', 1)[0])
    return '\n'.join(line for line in text.split('\n') if not re.match(r'#\d+ ', line))


def usage_limit(session, seconds, representative=False):
    """Claude's usage limit: a rejected rate_limit_event, the synthetic API error, its result.
    `representative` (the word REPRESENTATIVE after LIMIT <secs>): the top-level claim is the 7-day
    window, 4 days ahead, as Claude Code copies the representative-claim headers, while five_hour is
    the window that rejected, resetting in `seconds`."""
    resets = int(time.time()) + seconds
    info = {'status': 'rejected', 'resetsAt': resets, 'rateLimitType': 'five_hour', 'isUsingOverage': False}
    if representative:
        far = int(time.time()) + 4 * 86400
        info.update({'resetsAt': far, 'rateLimitType': 'seven_day', 'unifiedWindows': {
            'five_hour': {'utilization': 1.0, 'resetsAt': resets, 'status': 'rejected'},
            'seven_day': {'utilization': 0.9, 'resetsAt': far, 'status': 'allowed_warning'}}})
    words = "You've hit your 5-hour limit \u00b7 resets 12:10am (Asia/Seoul)"
    emit({'type': 'rate_limit_event', 'rate_limit_info': info, 'session_id': session})
    emit({'type': 'assistant', 'parent_tool_use_id': None, 'session_id': session, 'error': 'rate_limit',
          'api_error': 'usage_limit_reached', 'api_error_status': 429, 'api_error_params': {'rate_limit_info': info},
          'message': {'model': '<synthetic>', 'content': [{'type': 'text', 'text': words}],
                      'usage': {'input_tokens': 0, 'output_tokens': 0}}})
    emit({'type': 'result', 'subtype': 'success', 'is_error': True, 'result': words, 'session_id': session,
          'api_error_status': 429, 'api_error': 'usage_limit_reached', 'permission_denials': [],
          'usage': {'input_tokens': 0, 'output_tokens': 0}})


KEYCHAIN_REFUSED = ("Failed to refresh OAuth token: can't save to the Keychain. If locked, run "
                    "`security unlock-keychain`. If sandboxed, use `claude setup-token`. Otherwise, retry, then "
                    "`claude auth login`")


def auth_failure(session, words='Failed to authenticate: OAuth session expired and could not be refreshed'):
    """Claude's expired sign-in: the synthetic API error and its result, before any model call."""
    emit({'type': 'assistant', 'parent_tool_use_id': None, 'session_id': session, 'isApiErrorMessage': True,
          'message': {'model': '<synthetic>', 'content': [{'type': 'text', 'text': words}],
                      'usage': {'input_tokens': 0, 'output_tokens': 0}}})
    emit({'type': 'result', 'subtype': 'success', 'is_error': True, 'result': words, 'session_id': session,
          'permission_denials': [], 'usage': {'input_tokens': 0, 'output_tokens': 0}})


def blocked_403(session):
    """A 403 block page, as Claude Code wraps it: no sign-in failure, an API error of the turn."""
    words = 'Failed to authenticate. API Error: 403 Attention Required! | Cloudflare'
    emit({'type': 'assistant', 'parent_tool_use_id': None, 'session_id': session, 'isApiErrorMessage': True,
          'message': {'model': '<synthetic>', 'content': [{'type': 'text', 'text': words}],
                      'usage': {'input_tokens': 0, 'output_tokens': 0}}})
    emit({'type': 'result', 'subtype': 'success', 'is_error': True, 'result': words, 'session_id': session,
          'permission_denials': [], 'usage': {'input_tokens': 0, 'output_tokens': 0}})


def hang(path):
    """A turn that writes nothing until <path> exists: the host ends it by its quiet bound."""
    trace({'hang': path})
    while not os.path.exists(path):
        time.sleep(0.5)


def word_after(text, word):
    """The word after `word` in `text`, or None."""
    words = text.split()
    return words[words.index(word) + 1] if word in words and words.index(word) + 1 < len(words) else None


def background_turn(session, model):
    """A turn that starts a background subagent and ends without a result, as Claude 2.1.310 streams it."""
    job = {'task_id': 'a57e6485d4d828dfd', 'task_type': 'local_agent', 'description': 'review the diff'}
    emit({'type': 'assistant', 'parent_tool_use_id': None, 'session_id': session, 'message': {
        'model': model, 'content': [{'type': 'tool_use', 'id': 'toolu_bg', 'name': 'Agent', 'input': {'prompt': 'review'}}],
        'usage': {'input_tokens': 10, 'output_tokens': 5}}})
    emit({'type': 'system', 'subtype': 'background_tasks_changed', 'session_id': session,
          'tasks': [job, {'task_id': 'own', 'task_type': 'local_bash', 'description': 'watcher', 'ambient': True}]})
    emit({'type': 'system', 'subtype': 'task_started', 'session_id': session, 'task_id': job['task_id'],
          'tool_use_id': 'toolu_bg', 'task_type': 'local_agent', 'is_backgrounded': True, 'description': job['description']})
    emit({'type': 'result', 'subtype': 'success', 'is_error': False, 'result': 'The review runs in the background.',
          'session_id': session, 'permission_denials': [], 'usage': {'input_tokens': 10, 'output_tokens': 5}})


def background_notice(session):
    """The job ends: its notice, the live set with only Claude's own watcher, the init of Claude's own turn."""
    emit({'type': 'system', 'subtype': 'task_notification', 'session_id': session, 'task_id': 'a57e6485d4d828dfd',
          'tool_use_id': 'toolu_bg', 'status': 'completed', 'output_file': '', 'summary': 'review done'})
    emit({'type': 'system', 'subtype': 'background_tasks_changed', 'session_id': session,
          'tasks': [{'task_id': 'own', 'task_type': 'local_bash', 'description': 'watcher', 'ambient': True}]})
    emit({'type': 'system', 'subtype': 'init', 'session_id': session})


def end_without_result(session, left):
    """A notification turn with no model call, then a model turn with no result."""
    for usage in ({'input_tokens': 0, 'output_tokens': 0}, {'input_tokens': 10, 'output_tokens': 5}):
        emit({'type': 'result', 'subtype': 'success', 'is_error': False, 'result': '',
              'session_id': session, 'permission_denials': [], 'usage': usage})
    return left - 1


if __name__ == '__main__':
    # ^ How a stream agent ended goes to the trace: the host only says it "ended during a turn".
    try:
        main()
    except Exception:
        import traceback
        trace({'agent_crash': traceback.format_exc()[-1500:], 'pid': os.getpid(), 'session': SESSION})
        raise

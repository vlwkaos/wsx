"""The planned screens of README.md, drawn by hand in the TUI's colours (ui/theme.rs): no code of
the plan exists yet, so these are mockups, not captures. A line is markup: `{flags|text}` with
flags separated by commas: a colour (t text, m muted, s subtle, a accent, g working, y idle,
r error, d done, p secondary), `b` bold, `i` italic, `u` underline, `f` filled (the selected row).
"""
import re
import textwrap

COLOURS = {'t': (224, 229, 237), 'm': (143, 152, 166), 's': (99, 108, 123), 'a': (102, 153, 255),
           'g': (137, 220, 158), 'y': (226, 190, 118), 'r': (234, 105, 126), 'd': (91, 199, 188),
           'p': (184, 140, 240)}
CSS = {'b': 'font-weight:bold', 'i': 'font-style:italic', 'u': 'text-decoration:underline'}
TOKEN = re.compile(r'\{([a-z,]*)\|(.*?)\}', re.S)
DARK = (16, 16, 18)
FRAMES = '⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏'


def cells(markup):
    """A line of markup as cells [char, colour, filled, css]."""
    out, at = [], 0
    for found in TOKEN.finditer(markup):
        out += [[c, COLOURS['t'], False, ''] for c in markup[at:found.start()]]
        flags = found.group(1).split(',')
        colour = next((COLOURS[f] for f in flags if f in COLOURS), COLOURS['t'])
        css = ';'.join(CSS[f] for f in flags if f in CSS)
        out += [[c, DARK if 'k' in flags else colour, 'f' in flags, css] for c in found.group(2)]
        at = found.end()
    return out + [[c, COLOURS['t'], False, ''] for c in markup[at:]]


def fit(line, width):
    line = line[:width]
    return line + [[' ', COLOURS['t'], False, '']] * (width - len(line))


def wrap(markup, width, indent='  '):
    """Markup wrapped at spaces to `width`, each line after `indent`."""
    line = cells(markup)
    words, word, gaps = [], [], []
    for at, cell in enumerate(line):
        if cell[0] == ' ':
            words.append(word)
            word = []
            # ^ A gap inside one styled run (a link) keeps its style.
            same = 0 < at < len(line) - 1 and line[at - 1][1:] == line[at + 1][1:]
            gaps.append(cell[:1] + line[at - 1][1:] if same else cell)
        else:
            word.append(cell)
    words.append(word)
    rows, row = [], []
    for at, word in enumerate(words):
        if row and len(row) + 1 + len(word) > width - len(indent):
            rows.append(row)
            row = []
        row = row + ([gaps[at - 1]] if row else []) + word
    rows.append(row)
    return [cells(indent) + row for row in rows]


def table(rows, width):
    cols = [max(len(r[c]) for r in rows) for c in range(len(rows[0]))]
    out = []
    for n, row in enumerate(rows):
        text = ' │ '.join(cell.ljust(cols[i]) for i, cell in enumerate(row))
        out.append(cells('  ' + ('{t,b|%s}' % text if n == 0 else text)))
        if n == 0:
            out.append(cells('  {s|%s}' % '─┼─'.join('─' * w for w in cols)))
    return out


def message(name, time, lead, colour, body):
    head = cells('{%s,b|%s}%s  {s|%s}' % (colour, name, '{s|  lead}' if lead else '', time))
    return [head] + body + [cells('')]


def chat_pane(width, height, kind, title='wsx', agent='Thistle', focus=True):
    """A chat of the plan: title, status line, the messages bottom-aligned, the message line."""
    head = [fit(cells('{a|%s}{m| · %s (lead) · opus high}' % (title, agent)), width)]
    status = {'busy': '{g|%s %s (lead) is working: editing crates/wsx/src/home.rs}' % (FRAMES[2], agent)}.get(
        kind, '{s|%s (lead) is not running; a message starts it}' % agent)
    head.append(fit(cells(status), width))
    body = []
    if kind == 'events':
        body += message('You', '22:08', False, 'a', wrap('Ship the signup form and the receipt page.', width))
        body += message(agent, '22:10', True, 'd', wrap('Two tasks, working beside each other.', width))
        body += [cells('{g|▶} {a|#12} {g,b|Working} {m|· step 1 of 3: build · 6m}'),
                 cells('{y|⏸} {a|#14} {y,b|Waiting} {m|· after #12 to land}'),
                 cells('{y|⏸} {a|#12} {y,b|Ready} {m|· }{r|3 of 4 checks}{m| · waits on you to land}'),
                 cells('{y|⏸} {a|#15} {y,b|Waiting} {m|· after #14 to land}'), cells('')]
    elif kind == 'image':
        body += message('You', '22:20', False, 'a', wrap('Here is the receipt page.', width))
        body += message(agent, '22:21', True, 'd', wrap('Saved the capture of the receipt page next to the form check.', width))
        body += [cells('  {a,u|▣ receipt-page.png}  {m|218 KB · click or Enter opens it}'), cells('')]
    else:
        body += message('You', '22:14', False, 'a', wrap('Make the reclaim limit a setting.', width))
        body += message(agent, '22:15', True, 'd', (
            wrap('Done. The limit is a setting now: see {a,u|the limits page} and the {a,u|upstream notes}.', width)
            + [cells('')] + [cells('  {a,b|What changed}')]
            + wrap('{m|•} the key is {t,b|tasks.reclaimBelowGb}, default {t,i|10}', width)
            + wrap('{m|•} {y|wsx config set} changes it at any time', width)
            + [cells('  {s|▎ }{m,i|a lead may change any tuning number}'), cells('')]
            + table([['Key', 'Default'], ['reclaimBelowGb', '10'], ['minFreeGb', '5']], width) + [cells('')]
            + [cells('  {s|rust}'), cells('  {d|let limit = config.reclaim_below_gb();}')]))
    return head, body


def compose(width, text):
    """The message line grown to its wrapped lines, the cursor a filled cell at the end."""
    lines = textwrap.wrap(text, width - 2) or ['']
    rows = [cells('{m|> }' + lines[0])] + [cells('  ' + line) for line in lines[1:]]
    rows[-1] += [[' ', COLOURS['t'], True, '']]
    return rows


def page(head, body, bottom, width, height, hint):
    """Head, then the messages (the newest at the bottom), the message line, the footer."""
    room = height - len(head) - len(bottom)
    rows = (body[-room:] if room > 0 else [])
    rows = [fit([], width)] * (room - len(rows)) + [fit(row, width) for row in rows]
    return [fit(row, width) for row in head] + rows + [fit(row, width) for row in bottom]


def footer(width, hint, mode='CHAT'):
    return fit(cells('{k,f|%s} %s' % (mode, hint)), width)


def row_of(name, tail, line, time, width, on=False, busy=False, marks=''):
    one = '{t,b|%s}%s' % (name, ' {s|· %s}' % tail if tail else '')
    top = cells(one)
    tag = len(time) + (len(marks) + 1 if marks else 0)
    top = fit(top, width - tag - 1) + (cells(marks + ' ') if marks else []) + cells('{s|%s}' % time)
    spin = '{g|%s} ' % FRAMES[2] if busy else ''
    two = cells('  ' + spin + '{m|%s}' % (line if len(line) < width - 6 else line[:width - 7] + '…'))
    rows = [fit(top, width), fit(two, width)]
    if on:
        rows = [[[c, (250, 252, 255), True, css] for c, colour, _, css in row] for row in rows]
    return rows


HOME = [('wsx', '', 'Done. The limit is a setting now: see the limits page and the upstream…', '2m'),
        ('webapp', '', 'Two tasks, working beside each other.', '6m'),
        ('Disk limits', 'wsx', 'On it. One task: a lead-settable key with a 10 GB default.', '46m'),
        ('release', 'webapp', 'Friday, once the form check passes.', '3h')]


# ^ The marks: asks you, unread, as the web's Home row.
MARKS = {1: '{r,b|!1}', 2: '{a,b|●}'}


def home_rows(width, selected=0, busy=(0,)):
    out = []
    for n, (name, tail, line, time) in enumerate(HOME):
        out += row_of(name, tail, line, time, width, n == selected, n in busy, MARKS.get(n, ''))
    return out


def tabs(width, screen='Home'):
    a = '{k,f| Home }' if screen == 'Home' else '{t| Home }'
    return fit(cells(a + '  {t|For you}'), width)


def narrow(cols, rows, name):
    """One screen at a time, as today: Home, with the indicator on the busy row."""
    top = [tabs(cols), fit([], cols)] + home_rows(cols - 2)
    top = [fit(cells(' ') + row, cols) if len(row) < cols else row for row in top]
    out = top + [fit([], cols)] * (rows - len(top) - 1)
    return out + [footer(cols, '(j/k)move  (enter)open  (n)ew chat  (d)close chat  (?)help', 'HOME')]


def wide(cols, rows, selected, task=False):
    """Two panes: the chat list at the left, the selected row's chat beside it, live."""
    side = 36 if not task else 30
    kinds = ['busy', 'events']
    kind = kinds[selected] if selected < 2 else 'plain'
    title, agent = (HOME[selected][0], ['Thistle', 'Alder', 'Onyx', 'Fjord'][selected])
    chat_w = cols - side - 1
    task_w = 0
    if task:
        task_w = 76
        chat_w = cols - side - 1 - task_w - 1
    # ^ One width for every sidebar row: the divider is one straight column.
    # ^ The sidebar lists the chats only (every project's, newest first), from the top row.
    side_rows = home_rows(side - 1, selected, busy=(0,))
    side_rows = [fit(row, side) for row in side_rows]
    side_rows += [fit([], side)] * (rows - 1 - len(side_rows))
    head, body = chat_pane(chat_w, rows - 1, kind if kind != 'busy' else 'busy', title, agent)
    if kind == 'busy':
        body = chat_pane(chat_w, rows, 'markdown', title, agent)[1]
    pane = page(head, body, compose(chat_w, ''), chat_w, rows - 1, '')
    pane[-1] = fit(cells('{s|press i to write a message}'), chat_w)
    divider = cells('{s|│}')
    out = []
    detail = task_detail(task_w, rows - 1) if task else None
    for n in range(rows - 1):
        row = side_rows[n] + divider + fit(pane[n], chat_w)
        if task:
            row = row + divider + fit(detail[n], task_w)
        out.append(row)
    hint = '(j/k)move  Enter: open the chat  Tab: For you  (n)ew chat  (?)help'
    return out + [footer(cols, hint, 'CHATS')]


def task_detail(width, height):
    lines = ['{a,b|#12} {t,b|Receipt page}', '{y,b|Ready} {m|· 3 of 4 checks}', '',
             '{m|State}      {t|Ready}', '{m|Waits on}   {t|you, to land}', '{m|Goes}        {t|into main}',
             '{m|Agent}      {t|claude, opus high}', '{m|Checks}', '  {g|✓} fmt   {g|✓} build   {g|✓} clippy',
             '  {r|✗} nextest: 2 failed', '', '{m|(L)and  (a)nswer  (H)and  Esc: close}']
    return [fit(cells(' ' + line), width) for line in lines] + [fit([], width)] * (height - len(lines))


def full_chat(cols, rows, kind, text=''):
    head, body = chat_pane(cols, rows, kind)
    bottom = compose(cols, text) if text else [fit(cells('{s|> press i to write a message}'), cols)]
    hint = ('Enter: send  ⌥Enter: new line  Esc: done' if text else
            '(i)message  (/)find  ([/])link  (S)hell  (m)edia  Esc: back')
    rows_ = page(head, body, bottom, cols, rows - 1, hint)
    return rows_ + [footer(cols, hint)]


def screens(cols, rows):
    out = {
        'new-markdown': full_chat(cols, rows, 'plain'),
        'new-compose': full_chat(cols, rows, 'plain', 'Please make the free-disk reclaim limit a setting a lead can change at any '
                                 'time, keep tasks.minFreeGb as its own key, and tell me which files change before you '
                                 'start so that I can check the plan.'),
        'new-busy-chat': full_chat(cols, rows, 'busy'),
        'new-busy-home': narrow(cols, rows, 'busy-home'),
        'new-events': full_chat(cols, rows, 'events'),
        'new-image': full_chat(cols, rows, 'image'),
    }
    if cols >= 160:
        out['new-wide-a'] = wide(cols, rows, 0)
        out['new-wide-b'] = wide(cols, rows, 1)
        out['new-wide-task'] = wide(cols, rows, 1, task=True)
    return out

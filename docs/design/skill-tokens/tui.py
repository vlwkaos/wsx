"""The real `wsx chat` over render.mjs's fixture, written as HTML pages of the painted cells, with
each option painted over the skill words (no product code draws it yet). render.mjs runs it.
Arguments: the wsx binary, the project folder, the folder for the HTML files.
"""
import html
import os
import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[3] / 'scripts'))
from tui_pty import TuiPty  # noqa: E402

wsx, project, out = sys.argv[1:]
# crates/wsx/src/ui/theme.rs
ACCENT, CODE, TEXT = (102, 153, 255), (224, 151, 91), (224, 229, 237)
SKILL = re.compile(r'(?<!\S)/(?:owner:)?(?:vet|develop|be-ambitious|commit)(?![\w:/-]|\.\w)')
OPTIONS = {'a': None, 'b': (36, 43, 55), 'c': (24, 36, 62)}  # the fill behind the word


def page(option, inks, fills):
    rows, listed = [], False
    for ink_row, fill_row in zip(inks, fills):
        text = ''.join(char for char, _ in ink_row)
        # ^ The pick list, between its rule and the message line, keeps its colours.
        listed = text.lstrip().startswith('───') or listed and not text.lstrip().startswith('> ')
        skill = {at for found in SKILL.finditer(text) if not listed and ink_row[found.start()][1] != CODE
                 for at in range(*found.span())}
        task = {at for found in re.finditer(r'#\d+', text) if ink_row[found.start()][1] == ACCENT
                for at in range(*found.span())}
        spans = []
        for at, ((char, colour), (_, bold, filled)) in enumerate(zip(ink_row, fill_row)):
            fill = filled if isinstance(filled, tuple) else None
            if at in skill:
                colour, fill = ACCENT, OPTIONS[option] or fill
            style = 'color:#%02x%02x%02x' % (colour or TEXT)
            style += ';background:#%02x%02x%02x' % fill if fill else ''
            style += ';font-weight:bold' if bold else ''
            style += ';text-decoration:underline' if at in task else ''
            if spans and spans[-1][0] == style:
                spans[-1][1] += char
            else:
                spans.append([style, char])
        rows.append(''.join('<span style="%s">%s</span>' % (style, html.escape(words)) for style, words in spans))
    # ^ From the first message down: the empty rows above say nothing.
    first = next(at for at, row in enumerate(inks) if ''.join(char for char, _ in row).lstrip().startswith('You'))
    return ('<!doctype html><meta charset="utf-8"><body style="margin:0;background:#08090b">'
            '<pre style="display:inline-block;margin:0;padding:12px;font:14px/18px Menlo,monospace">%s</pre>'
            % '\n'.join(rows[first:]))


def write(state):
    inks, fills = tui.cells(colors=True), tui.cells()
    for option in OPTIONS:
        Path(out, 'tui-%s-%s.html' % (state, option)).write_text(page(option, inks, fills))


tui = TuiPty([wsx, 'chat'], project, dict(os.environ), rows=24, cols=88)
try:
    tui.wait_text(r'Running', 'chat mode did not list the chats', idle=0.5)
    # ^ The row under the first is the chat with the messages.
    tui.send('j')
    tui.send('\r')
    print(tui.wait_text(r'Running', 'the chat did not open', idle=1))
    tui.send('i')
    tui.send('/ve')
    print(tui.wait_text(r'/develop', 'the / list did not open', idle=0.5))
    write('typing')
    tui.send('t #602 first')
    print(tui.wait_text(r'/vet #602 first', 'the message was not typed', idle=0.5))
    write('typed')
finally:
    tui.close()

#!/usr/bin/env python3
"""The mockups of README.md: the new Settings > Notifications at 390 px, from the real app.css and
theme tokens, with the markup of web/settings.js `Push`. Run from the repository:
    python3 -B docs/design/notifications/mock.py"""
import subprocess
import tempfile
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
WEB = ROOT / "crates/wsx-web/web"
CHROME = "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
theme = tomllib.loads((WEB / "themes/default/theme.toml").read_text())

SWITCH = """<div class="notify"><label class="option option-row"><span class="option-text">{label}<span class="option-hint">{hint}</span></span>
<input type="checkbox" role="switch" checked></label>
<div class="option-sound"><span class="option-hint">Sound</span><div class="segmented" role="radiogroup">
<label class="button button-quiet button-sm segment"><input type="radio" name="{name}" checked>With sound</label>
<label class="button button-quiet button-sm segment"><input type="radio" name="{name}">Silent</label></div></div></div>"""

PAGE = """<!doctype html><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<link rel="stylesheet" href="file://{css}"><style>:root{{{tokens}}} body{{margin:0 auto;width:390px}}
.remind{{display:flex;align-items:center;gap:var(--space-2)}} .remind .input{{width:4.5rem;text-align:center}}</style>
<body data-theme="default"><div id="app"><div class="page"><h1 class="title">Settings</h1>
<nav class="subtabs segmented"><a class="button button-quiet button-sm" aria-current="page">General</a>
<a class="button button-quiet button-sm">UI</a><a class="button button-quiet button-sm">Usage</a></nav>
<div class="scroll settings"><section aria-label="Notifications"><h2 class="label">Notifications</h2><div class="options">
{switches}
<label class="option option-row"><span class="option-text">Remind me after<span class="option-hint">{hint}</span></span>
<span class="remind"><input class="input" type="number" inputmode="numeric" min="0" max="720" value="{hours}" aria-label="Hours until a reminder"> hours</span></label>
</div><p class="option-note muted">Silent shows the notice with no sound and no vibration. A web page cannot vibrate without a sound.</p></section>
<section aria-label="Version"><h2 class="label">Version</h2><p class="version">wsx 0.31.0 · <code>86ecca1b</code></p></section>
</div></div></div></body>"""


def shot(scheme, hours, name):
    tokens = {**theme["tokens"], **(theme["tokens_dark"] if scheme == "dark" else {})}
    css = "".join(f"--{key}:{value};" for key, value in tokens.items())
    hint = "Then every %d hours; 0 is off" % hours if hours else "Reminders are off"
    switches = "".join(
        SWITCH.format(label=label, hint=hint_, name=key)
        for key, label, hint_ in (("chat", "A chat needs me", "Asks, answers, reminders"), ("agent", "An agent needs me", "A session wants input"))
    )
    html = PAGE.format(css=WEB / "app.css", tokens=css, switches=switches, hours=hours, hint=hint)
    with tempfile.TemporaryDirectory() as tmp:
        page = Path(tmp) / "page.html"
        page.write_text(html)
        out = Path(__file__).parent / f"{name}.png"
        subprocess.run([CHROME, "--headless=new", "--disable-gpu", "--no-sandbox", "--hide-scrollbars", f"--user-data-dir={tmp}/p",
                        "--force-device-scale-factor=2", "--window-size=500,600", f"--screenshot={out}", f"file://{page}"],
                       check=True, capture_output=True, timeout=60)
        # ^ Headless Chrome is at least 500 px wide: the 390 px page is centred in it and the picture is cut to the page.
        subprocess.run(["sips", "-c", "1200", "780", str(out)], check=True, capture_output=True)
        print(out)


for scheme in ("dark", "light"):
    shot(scheme, 4, f"settings-390-{scheme}")
    shot(scheme, 0, f"settings-390-{scheme}-off")

"""Captures the built chat in the real TUI (docs/design/task-asks/README.md) on the dev instance whose chat `lead` holds
the log of stage-built.py: the chat with its thread bars, the Threads list (`T`) and a thread opened from it. Writes
built/tui-<screen>-<columns>.txt, the screen as text; capture-tui.mjs draws them as pictures.
    eval "$(scripts/dev.sh env)"; python3 -I docs/design/task-asks/capture-tui.py <out dir>"""
import os
import sys
import time

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "../../../scripts"))
from tui_pty import TuiPty  # noqa: E402

out = sys.argv[1]
os.makedirs(out, exist_ok=True)
env = {key: value for key, value in os.environ.items() if key not in ("WSX_TASK_BROKER", "WSX_AGENT_TREE")}
env["TERM"] = "xterm-256color"
for cols in (80, 160):
    tui = TuiPty(["wsx", "chat"], os.getcwd(), env, rows=30, cols=cols)
    try:
        tui.wait_text(r"scratch", "Home shows no chat row", seconds=30, idle=0.5)
        tui.send("\r")
        tui.wait_text(r"press i|\(i\)message", "the chat did not open", seconds=30, idle=0.5)
        time.sleep(0.8)

        def save(name):
            with open(os.path.join(out, f"tui-{name}-{cols}.txt"), "w") as file:
                file.write(tui.text().rstrip() + "\n")

        save("chat")
        tui.send("T")
        tui.wait_text(r"Threads\s+\d", "the Threads list did not open", seconds=10, idle=0.3)
        save("threads")
        tui.send("\r")
        tui.wait_text(r"Thread ·|› Thread", "the thread did not open", seconds=10, idle=0.3)
        tui.send("j")
        time.sleep(1.5)
        save("thread")
    finally:
        tui.close()
print("captured into", out)

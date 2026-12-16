import os, socket, sys
path = sys.argv[2]
if sys.argv[1] == "recv":
    s = socket.socket(socket.AF_UNIX); s.bind(path); s.listen(1); c, _ = s.accept()
    msg, fds, _, _ = socket.recv_fds(c, 16, 2)
    m, t = fds; os.write(t, b"hello\n"); print("recv: pty fds", fds, "read", os.read(m, 64))
else:
    m, t = os.openpty(); c = socket.socket(socket.AF_UNIX); c.connect(path); socket.send_fds(c, [b"x"], [m, t]); print("send: ok")

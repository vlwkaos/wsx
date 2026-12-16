/* The C that daemon_piece.goose calls: Goose v2026.6 has no process or socket
   API. Each function takes and returns only scalars, byte slices (sl_u8) and
   a builder C appends to (gs_rref): what an `extern fn` can pass. A Goose
   bool is a uint8_t here. */
#include <errno.h>
#include <spawn.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <sys/wait.h>
#include <unistd.h>

extern char **environ;

/* Runs the program named by `args` (arguments each ended by a NUL byte) with
   stdout on a pipe, appends its output and returns its exit code; -1 when it
   cannot start. */
static int32_t wsx_run(sl_u8 args, gs_rref out) {
    char *argv[33];
    int argc = 0;
    for (int64_t i = 0; i < args.len && argc < 32;) {
        argv[argc++] = (char *)args.data + i;
        while (i < args.len && args.data[i]) i++;
        if (i == args.len) return -1; /* the last argument has no NUL */
        i++;
    }
    argv[argc] = NULL;
    int fds[2];
    if (argc == 0 || pipe(fds) != 0) return -1;
    posix_spawn_file_actions_t actions;
    posix_spawn_file_actions_init(&actions);
    posix_spawn_file_actions_adddup2(&actions, fds[1], 1);
    posix_spawn_file_actions_addclose(&actions, fds[0]);
    posix_spawn_file_actions_addclose(&actions, fds[1]);
    pid_t pid;
    int failed = posix_spawnp(&pid, argv[0], &actions, NULL, argv, environ);
    posix_spawn_file_actions_destroy(&actions);
    close(fds[1]);
    if (failed) { close(fds[0]); return -1; }
    char buf[4096];
    ssize_t n;
    while ((n = read(fds[0], buf, sizeof buf)) > 0 || (n < 0 && errno == EINTR))
        if (n > 0) gs_bld_append(out, buf, (size_t)n);
    close(fds[0]);
    int status = 0;
    while (waitpid(pid, &status, 0) < 0 && errno == EINTR) {}
    return WIFEXITED(status) ? WEXITSTATUS(status) : -1;
}

static int wsx_unix_addr(sl_u8 path, struct sockaddr_un *addr) {
    memset(addr, 0, sizeof *addr);
    addr->sun_family = AF_UNIX;
    if (path.len <= 0 || (size_t)path.len >= sizeof addr->sun_path) return -1;
    memcpy(addr->sun_path, path.data, (size_t)path.len);
    return 0;
}

static int32_t wsx_unix_listen(sl_u8 path) {
    struct sockaddr_un addr;
    if (wsx_unix_addr(path, &addr) != 0) return -1;
    int fd = socket(AF_UNIX, SOCK_STREAM, 0);
    if (fd < 0) return -1;
    unlink(addr.sun_path);
    if (bind(fd, (struct sockaddr *)&addr, sizeof addr) != 0 || listen(fd, 8) != 0) { close(fd); return -1; }
    return fd;
}

static int32_t wsx_unix_accept(int32_t fd) { return accept(fd, NULL, NULL); }

static int32_t wsx_unix_connect(sl_u8 path) {
    struct sockaddr_un addr;
    if (wsx_unix_addr(path, &addr) != 0) return -1;
    int fd = socket(AF_UNIX, SOCK_STREAM, 0);
    if (fd < 0) return -1;
    if (connect(fd, (struct sockaddr *)&addr, sizeof addr) != 0) { close(fd); return -1; }
    return fd;
}

static uint8_t wsx_write(int32_t fd, sl_u8 data) {
    for (int64_t done = 0; done < data.len;) {
        ssize_t n = write(fd, data.data + done, (size_t)(data.len - done));
        if (n < 0 && errno == EINTR) continue;
        if (n <= 0) return 0;
        done += n;
    }
    return 1;
}

/* Appends one line without its newline; false at end of stream. */
static uint8_t wsx_read_line(int32_t fd, gs_rref out) {
    char c;
    for (;;) {
        ssize_t n = read(fd, &c, 1);
        if (n < 0 && errno == EINTR) continue;
        if (n <= 0) return 0;
        if (c == '\n') return 1;
        gs_bld_append(out, &c, 1);
    }
}

static void wsx_close(int32_t fd) { close(fd); }

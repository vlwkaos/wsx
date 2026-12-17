/* The one C layer of every Goose program in wsx (docs/design/goose-rewrite.md "The C layer").
   Goose v2026.6 has no process, descriptor or poll API, so each call here takes and returns
   only scalars, byte slices (sl_u8) and a builder C appends to (gs_rref): what an `extern fn`
   can pass. A namespaced Goose struct has a generated C name, so none crosses. A Goose bool
   is a uint8_t. Included after Goose's type declarations (`goose build --include`). */
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
#ifdef __APPLE__
#include <libproc.h>
#endif

extern char **environ;

/* A write to a pipe whose reader ended is an error to read, not a signal. */
static void wsx_init(void) { signal(SIGPIPE, SIG_IGN); }

static int64_t wsx_now_ms(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (int64_t)ts.tv_sec * 1000 + ts.tv_nsec / 1000000;
}

static int64_t wsx_epoch(void) { return (int64_t)time(NULL); }

/* `strerror (os error N)`, as Rust's io::Error prints it. */
static void wsx_strerror(int32_t code, gs_rref out) {
    char buf[160];
    int n = snprintf(buf, sizeof buf, "%s (os error %d)", strerror(code), code);
    gs_bld_append(out, buf, (size_t)n);
}

/* A close-on-exec pipe: read end | write end << 32, or -1. */
static int64_t wsx_pipe(void) {
    int fds[2];
    if (pipe(fds) != 0) return -1;
    for (int i = 0; i < 2; i++) fcntl(fds[i], F_SETFD, FD_CLOEXEC);
    return (int64_t)fds[0] | (int64_t)fds[1] << 32;
}

static void wsx_set_nonblock(int32_t fd) { fcntl(fd, F_SETFL, fcntl(fd, F_GETFL) | O_NONBLOCK); }

/* Created or emptied, mode 0600 (the umask may remove more). -1 on failure. */
static int32_t wsx_open_private(sl_u8 path) {
    char *name = strndup((const char *)path.data, (size_t)path.len);
    int fd = open(name, O_WRONLY | O_CREAT | O_TRUNC | O_CLOEXEC, 0600);
    free(name);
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

/* A non-blocking write of data[from..]: the bytes taken, 0 when the pipe is full, -1 when it
   is closed. */
static int64_t wsx_write_some(int32_t fd, sl_u8 data, int64_t from) {
    for (;;) {
        ssize_t n = write(fd, data.data + from, (size_t)(data.len - from));
        if (n >= 0) return n;
        if (errno == EINTR) continue;
        return errno == EAGAIN ? 0 : -1;
    }
}

/* Appends up to max bytes: the count, 0 at end of stream, -1 on an error. */
static int64_t wsx_read(int32_t fd, gs_rref out, int64_t max) {
    char buf[16384];
    if (max > (int64_t)sizeof buf) max = sizeof buf;
    for (;;) {
        ssize_t n = read(fd, buf, (size_t)max);
        if (n < 0 && errno == EINTR) continue;
        if (n < 0) return -1;
        if (n > 0) gs_bld_append(out, buf, (size_t)n);
        return n;
    }
}

static void wsx_fsync(int32_t fd) { fsync(fd); }
static void wsx_close(int32_t fd) { if (fd >= 0) close(fd); }

/* Bit 0: `a` has data or ended; bit 1: `b`; bit 2: `w` takes a write. A negative fd is not
   watched. Waits at most timeout_ms. */
static int32_t wsx_poll3(int32_t a, int32_t b, int32_t w, int32_t timeout_ms) {
    struct pollfd fds[3] = {{a, POLLIN, 0}, {b, POLLIN, 0}, {w, POLLOUT, 0}};
    if (poll(fds, 3, timeout_ms) <= 0) return 0;
    int32_t mask = 0;
    if (fds[0].revents) mask |= 1;
    if (fds[1].revents) mask |= 2;
    if (fds[2].revents) mask |= 4;
    return mask;
}

/* The start of `pid` in Unix milliseconds, which tells it from a later process with its pid
   (wsx_core::runtime::process_identity); -1 when it is gone. */
static int64_t wsx_process_start(int32_t pid) {
#ifdef __APPLE__
    struct proc_bsdinfo info;
    if (proc_pidinfo(pid, PROC_PIDTBSDINFO, 0, &info, sizeof info) != (int)sizeof info) return -1;
    return (int64_t)info.pbi_start_tvsec * 1000 + (int64_t)info.pbi_start_tvusec / 1000;
#else
    char path[64], text[2048];
    snprintf(path, sizeof path, "/proc/%d/stat", pid);
    FILE *file = fopen(path, "r");
    if (!file) return -1;
    size_t n = fread(text, 1, sizeof text - 1, file);
    fclose(file);
    text[n] = 0;
    char *close_paren = strrchr(text, ')');
    if (!close_paren) return -1;
    /* Field 22 is the 20th after the command name. */
    char *cursor = close_paren + 1;
    for (int field = 0; field < 19; field++) {
        cursor = strchr(cursor + 1, ' ');
        if (!cursor) return -1;
    }
    long long ticks = atoll(cursor + 1);
    long long boot = -1;
    file = fopen("/proc/stat", "r");
    if (!file) return -1;
    char line[256];
    while (fgets(line, sizeof line, file))
        if (sscanf(line, "btime %lld", &boot) == 1) break;
    fclose(file);
    long per_second = sysconf(_SC_CLK_TCK);
    if (boot < 0 || per_second <= 0) return -1;
    return boot * 1000 + ticks * 1000 / per_second;
#endif
}

/* Starts the program argv[0] (arguments each ended by a NUL byte; `env` is `NAME=value` the
   same way, replacing the environment when clear_env, else laid over it) in its own process
   group with stdin/stdout/stderr on the given descriptors and `cwd` as its folder when it is
   not empty. In the child, before exec and still in the caller's group, it writes
   `<pid> <start>` to `pidfile`, then takes its own group, so a cancel at any moment reaches it.
   The pid, or -errno when the command could not start. */
static int64_t wsx_spawn(sl_u8 args, sl_u8 env, uint8_t clear_env, sl_u8 cwd, sl_u8 pidfile,
                         int32_t in_fd, int32_t out_fd, int32_t err_fd) {
    int64_t argc = 0, envc = 0, extra = 0;
    for (int64_t i = 0; i < args.len; i++) argc += args.data[i] == 0;
    for (int64_t i = 0; i < env.len; i++) envc += env.data[i] == 0;
    for (char **e = environ; *e; e++) extra++;
    char **argv = calloc((size_t)argc + 1, sizeof *argv);
    char **envp = calloc((size_t)(envc + extra) + 1, sizeof *envp);
    char *cwd_name = strndup((const char *)cwd.data, (size_t)cwd.len);
    char *pid_name = strndup((const char *)pidfile.data, (size_t)pidfile.len);
    if (!argv || !envp || !cwd_name || !pid_name || argc == 0) return -ENOMEM;
    int64_t at = 0, n = 0;
    for (int64_t i = 0; i < args.len; i++)
        if (args.data[i] == 0) { argv[n++] = (char *)args.data + at; at = i + 1; }
    int64_t count = 0;
    if (!clear_env) {
        for (char **e = environ; *e; e++) {
            const char *eq = strchr(*e, '=');
            size_t name_len = eq ? (size_t)(eq - *e) : strlen(*e);
            int replaced = 0;
            for (int64_t i = 0, start = 0; i < env.len; i++) {
                if (env.data[i]) continue;
                const char *entry = (const char *)env.data + start;
                if (!strncmp(entry, *e, name_len) && entry[name_len] == '=') replaced = 1;
                start = i + 1;
            }
            if (!replaced) envp[count++] = *e;
        }
    }
    for (int64_t i = 0, start = 0; i < env.len; i++)
        if (env.data[i] == 0) { envp[count++] = (char *)env.data + start; start = i + 1; }
    int errs[2];
    if (pipe(errs) != 0) return -errno;
    for (int i = 0; i < 2; i++) fcntl(errs[i], F_SETFD, FD_CLOEXEC);
    pid_t pid = fork();
    if (pid < 0) return -errno;
    if (pid == 0) {
        int code = 0;
        signal(SIGPIPE, SIG_DFL);
        sigset_t none;
        sigemptyset(&none);
        sigprocmask(SIG_SETMASK, &none, NULL);
        if (dup2(in_fd, 0) < 0 || dup2(out_fd, 1) < 0 || dup2(err_fd, 2) < 0) code = errno;
        if (!code && cwd.len > 0 && chdir(cwd_name) != 0) code = errno;
        if (!code) {
            int mark = open(pid_name, O_WRONLY | O_CREAT | O_TRUNC, 0600);
            if (mark < 0) code = errno;
            else {
                char text[96];
                int64_t start = wsx_process_start(getpid());
                int len = start < 0 ? snprintf(text, sizeof text, "%d ", (int)getpid())
                                    : snprintf(text, sizeof text, "%d %lld", (int)getpid(), (long long)start);
                if (write(mark, text, (size_t)len) != len) code = errno;
                close(mark);
            }
        }
        if (!code && setpgid(0, 0) != 0) code = errno;
        if (!code) {
            environ = envp;
            execvp(argv[0], argv);
            code = errno;
        }
        (void)!write(errs[1], &code, sizeof code);
        _exit(127);
    }
    close(errs[1]);
    int code = 0;
    ssize_t got;
    while ((got = read(errs[0], &code, sizeof code)) < 0 && errno == EINTR) {}
    close(errs[0]);
    free(argv); free(envp); free(cwd_name); free(pid_name);
    if (got == (ssize_t)sizeof code) {
        while (waitpid(pid, NULL, 0) < 0 && errno == EINTR) {}
        return -code;
    }
    return pid;
}

/* -1 while it runs, -2 when a signal ended it, else its exit code. Reaps it. */
static int32_t wsx_try_wait(int32_t pid) {
    int status = 0;
    pid_t done;
    while ((done = waitpid(pid, &status, WNOHANG)) < 0 && errno == EINTR) {}
    if (done == 0) return -1;
    if (done < 0) return -2;
    return WIFEXITED(status) ? WEXITSTATUS(status) : -2;
}

static int wsx_group_exists(pid_t pgid) { return kill(-pgid, 0) == 0 || errno != ESRCH; }

static int wsx_wait_gone(pid_t pgid, int64_t limit_ms) {
    int64_t deadline = wsx_now_ms() + limit_ms;
    for (;;) {
        /* A child of this process is a zombie until reaped, and a zombie keeps its group. */
        waitpid(-pgid, NULL, WNOHANG);
        if (!wsx_group_exists(pgid)) return 1;
        if (wsx_now_ms() >= deadline) return 0;
        usleep(20000);
    }
}

/* SIGTERM the group, give it grace_ms, then SIGKILL what is left and wait 2 s for it to go
   (wsx_core::process::terminate_group). Not our own group and not init's. */
static void wsx_terminate_group(int32_t pgid, int64_t grace_ms) {
    if (pgid <= 1 || pgid == getpgrp()) return;
    if (grace_ms > 0) {
        kill(-pgid, SIGTERM);
        if (wsx_wait_gone(pgid, grace_ms)) return;
    }
    kill(-pgid, SIGKILL);
    if (grace_ms > 0) wsx_wait_gone(pgid, 2000);
}

static int64_t wsx_file_size(sl_u8 path) {
    char *name = strndup((const char *)path.data, (size_t)path.len);
    struct stat info;
    int64_t size = stat(name, &info) == 0 ? (int64_t)info.st_size : 0;
    free(name);
    return size;
}

/* The old file or all of the new, mode 0600: a sibling file written, synced and renamed. */
static uint8_t wsx_write_atomic(sl_u8 path, sl_u8 data) {
    char *name = strndup((const char *)path.data, (size_t)path.len);
    char temporary[4096];
    const char *slash = strrchr(name, '/');
    int len = snprintf(temporary, sizeof temporary, "%.*s.%s.%d.tmp", slash ? (int)(slash - name + 1) : 0,
                       name, slash ? slash + 1 : name, (int)getpid());
    uint8_t ok = 0;
    if (len > 0 && len < (int)sizeof temporary) {
        int fd = open(temporary, O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW | O_CLOEXEC, 0600);
        if (fd >= 0) {
            ok = fchmod(fd, 0600) == 0 && wsx_write(fd, data) && fsync(fd) == 0;
            close(fd);
            ok = ok && rename(temporary, name) == 0;
            if (!ok) unlink(temporary);
        }
    }
    free(name);
    return ok;
}

// The Goose side of wsx_os.h: the system calls every wsx Goose program shares. Each takes and
// returns only scalars and bytes (see the header for why). ref: docs/design/goose-rewrite.md
namespace wsx_os;

extern fn wsx_init();
extern fn wsx_now_ms() -> i64;
extern fn wsx_epoch() -> i64;
extern fn wsx_strerror(code: i32, out: u8[>..]&);
extern fn wsx_pipe() -> i64;
extern fn wsx_set_nonblock(fd: i32);
extern fn wsx_open_private(path: const u8[:]) -> i32;
extern fn wsx_write(fd: i32, data: const u8[:]) -> bool;
extern fn wsx_write_some(fd: i32, data: const u8[:], from: i64) -> i64;
extern fn wsx_read(fd: i32, out: u8[>..]&, max: i64) -> i64;
extern fn wsx_fsync(fd: i32);
extern fn wsx_close(fd: i32);
extern fn wsx_poll3(a: i32, b: i32, w: i32, timeout_ms: i32) -> i32;
extern fn wsx_process_start(pid: i32) -> i64;
extern fn wsx_spawn(args: const u8[:], env: const u8[:], clear_env: bool, cwd: const u8[:], pidfile: const u8[:], in_fd: i32, out_fd: i32, err_fd: i32) -> i64;
extern fn wsx_try_wait(pid: i32) -> i32;
extern fn wsx_terminate_group(pgid: i32, grace_ms: i64);
extern fn wsx_file_size(path: const u8[:]) -> i64;
extern fn wsx_write_atomic(path: const u8[:], data: const u8[:]) -> bool;

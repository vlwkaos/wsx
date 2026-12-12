fn main() -> std::process::ExitCode {
    // ^ Whoever started it, wsxd and every session it starts are no task's: a task's end stops
    // what carries the task's mark (docs/tasks.md "Close"), and no session's wsx acts for an
    // agent (docs/secrets.md "The model"). Removed while only this thread runs.
    std::env::remove_var(wsx_core::process::OWNER_ENV);
    std::env::remove_var(wsx_core::task::owner::ACTOR_ENV);
    // ^ The build cache layer (docs/design/sccache/README.md): every build wsxd's sessions run
    // goes through the machine's one sccache server. Set while only this thread runs.
    wsx_core::buildcache::export();
    wsx_daemon::guard_memory();
    let mut arguments = std::env::args_os();
    let _program = arguments.next();
    let result = match arguments.next() {
        Some(argument) if argument == wsx_daemon::RESUME_SUPERVISOR_ARG => {
            wsx_daemon::run_resume_supervisor(arguments)
        }
        Some(argument) if argument == wsx_daemon::HANDOFF_IMPORT_ARG => {
            wsx_daemon::run_handoff_import(arguments)
        }
        Some(argument) if argument == wsx_core::runtime::ROUTINE_RUN_ARG => {
            wsx_daemon::run_routine_run(arguments)
        }
        Some(_) => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "unexpected wsxd argument",
        )),
        None => wsx_daemon::run(),
    };
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("wsxd: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}

/// wsxd keeps the current folder of the `wsx` that started it, and a task's copy a process
/// holds by its folder is not removed (docs/tasks.md "Close"): the owner's daemon lives in `/`.
/// Every path it is given is absolute.
fn leave_the_folder() {
    let _ = std::env::set_current_dir("/");
}

fn main() -> std::process::ExitCode {
    // ^ Whoever started it, wsxd and every session it starts are no task's: a check's end stops
    // what carries the check's mark (docs/tasks.md "Close"), and no session's wsx acts for an
    // agent (docs/secrets.md "The model"). Removed while only this thread runs.
    std::env::remove_var(wsx_core::process::OWNER_ENV);
    std::env::remove_var(wsx_core::task::owner::ACTOR_ENV);
    wsx_daemon::guard_memory();
    let mut arguments = std::env::args_os();
    let _program = arguments.next();
    let result = match arguments.next() {
        Some(argument) if argument == wsx_daemon::RESUME_SUPERVISOR_ARG => {
            wsx_daemon::run_resume_supervisor(arguments)
        }
        Some(argument) if argument == wsx_daemon::HANDOFF_IMPORT_ARG => {
            leave_the_folder();
            wsx_daemon::run_handoff_import(arguments)
        }
        Some(argument) if argument == wsx_core::runtime::ROUTINE_RUN_ARG => {
            wsx_daemon::run_routine_run(arguments)
        }
        Some(_) => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "unexpected wsxd argument",
        )),
        None => {
            leave_the_folder();
            wsx_daemon::run()
        }
    };
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("wsxd: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}

//! `wsx local-model`: whether this device's local-model floor would answer, step by step, with
//! the one thing to do for each missing part (docs/local-model.md). It starts and installs
//! nothing and never prints the key.
use super::*;
use crate::project::floor;

pub(super) fn cmd_local_model(json: bool) -> Result<()> {
    let report = floor::report();
    if json {
        print_json(&report)?;
    } else {
        for name in ["url", "key_file", "model_id"] {
            let setting = &report.settings[name];
            println!(
                "{name}: {} ({})",
                setting["value"].as_str().unwrap_or_default(),
                setting["from"].as_str().unwrap_or_default()
            );
        }
        for step in &report.steps {
            println!("{:<5} {}: {}", step.state, step.name, step.detail);
            if let Some(fix) = &step.fix {
                println!("      -> {fix}");
            }
        }
        println!(
            "{}",
            if report.ok {
                "the local model floor would answer"
            } else {
                "the local model floor would not answer"
            }
        );
    }
    // ^ The report is printed: the status carries the answer to a script.
    if !report.ok {
        std::process::exit(1);
    }
    Ok(())
}

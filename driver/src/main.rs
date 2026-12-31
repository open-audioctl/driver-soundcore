//! Out-of-process `DriverRpc v1` stdio entrypoint for `open-audioctl-driver-soundcore`.

use std::process::ExitCode;

use open_audioctl_driver_runtime::cli::{
    CliAction, CliProfile, ServeMode, parse_cli_args, print_models_json, run_stdio,
};
use open_audioctl_driver_soundcore::SoundcoreDriver;
use open_audioctl_soundcore::models_summary;

const BINARY: &str = "open-audioctl-driver-soundcore";
const USAGE: &str = "usage: open-audioctl-driver-soundcore [--fixture-dir <DIR> | models --json | mode-dry-run ...]";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let action = match parse_cli_args(&args, CliProfile::Offline, USAGE) {
        Ok(action) => action,
        Err(usage) => {
            eprintln!("{usage}");
            return ExitCode::from(2);
        }
    };

    match action {
        CliAction::Help => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
        CliAction::ModelsJson => print_models_json(BINARY, &models_summary()),
        CliAction::ModeDryRun(_) => {
            eprintln!(
                "open-audioctl-driver-soundcore: mode-dry-run is not supported for Soundcore VR P10 (read-only driver; safe mode write commands are unavailable)"
            );
            ExitCode::from(2)
        }
        CliAction::Serve { mode, .. } => {
            let driver = match mode {
                ServeMode::Live => SoundcoreDriver::live(),
                ServeMode::Fixture(dir) => SoundcoreDriver::fixture(dir),
            };
            run_stdio(BINARY, driver, None)
        }
    }
}

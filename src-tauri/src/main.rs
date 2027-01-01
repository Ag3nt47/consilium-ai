// Prevents an extra console window on Windows in release builds. (As the terminal command, the
// program attaches to the terminal it was started from; see `cli::main`.)
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // A local Aurelia child owns these pipes. Do not start the CLI, window or council.
    if args.first().is_some_and(|arg| arg == "--aurelia-provider-stdio") {
        if args.len() != 1 {
            std::process::exit(2);
        }
        std::process::exit(match consilium_lib::serve_aurelia_provider_stdio() {
            Ok(()) => 0,
            Err(_) => 1,
        });
    }
    // `consilium chat` and the other commands run in the terminal; no command opens the app.
    if consilium_lib::cli::wants_cli(&args) {
        std::process::exit(consilium_lib::cli::main(args));
    }
    consilium_lib::run()
}

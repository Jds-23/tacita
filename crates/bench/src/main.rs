use proof_system::config::SPEND_PARAMETERS;

mod audit;
mod check;
mod export;
mod harness;
mod security;
mod tradeoffs;

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    match arguments.as_slice() {
        ["check", wasm] => check::run(wasm),
        ["export", directory] => export::run(directory),
        ["tradeoffs", tunable, baseline] => tradeoffs::run(tunable, baseline),
        ["security"] => security::sweep(&SPEND_PARAMETERS),
        _ => {
            eprintln!(
                "usage: bench check <verifier.wasm> | bench export <directory> | bench tradeoffs <tunable.wasm> <baseline.wasm> | bench security"
            );
            std::process::exit(2);
        }
    }
}

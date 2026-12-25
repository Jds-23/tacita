mod artifacts;
mod footprint;
mod reference;
mod rules;
mod trades;
mod trees;
mod world;

use std::path::Path;
use std::process::ExitCode;

use world::Artifacts;

fn read(path: &Path) -> Vec<u8> {
    std::fs::read(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn check(directory: &Path) {
    let artifacts = Artifacts {
        pool: read(&directory.join("pool.wasm")),
        adapter: read(&directory.join("adapter.wasm")),
        hostile: read(&directory.join("hostile.wasm")),
        stub: read(&directory.join("stub_verifier.wasm")),
    };
    artifacts::run(&artifacts);
    let sections: [(&str, fn(&Artifacts)); 15] = [
        ("accepted operations", rules::accepted),
        ("nullifiers and commitments", rules::nullifiers_and_commitments),
        ("statement binding", rules::statement_binding),
        ("signed arguments", rules::signed_arguments),
        ("stale simulations", footprint::stale_simulations),
        ("deployments", rules::deployments),
        ("arguments", rules::arguments),
        ("expiry", rules::expiry),
        ("administration", rules::administration),
        ("copied swap proof", trades::copied_swap),
        ("hostile adapters", trades::hostile_adapters),
        ("hostile tokens", trades::hostile_tokens),
        ("orders", trades::orders),
        ("tree growth", trees::growth),
        ("tree limits", |artifacts| {
            trees::root_history(artifacts);
            trees::distant_positions(artifacts);
            trees::lifetimes(artifacts);
        }),
    ];
    for (name, section) in sections {
        println!("== {name}");
        section(&artifacts);
    }
    println!("contract check passed");
}

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    match arguments.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["check", directory] => check(Path::new(directory)),
        ["refuse-stub", path] => {
            if artifacts::is_stub(&read(Path::new(path))) {
                eprintln!("{path} is the stub verifier");
                return ExitCode::FAILURE;
            }
        }
        _ => {
            eprintln!("usage: contract-check check <wasm directory> | refuse-stub <wasm>");
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

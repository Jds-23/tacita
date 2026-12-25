mod audit;
mod check;
mod export;
mod forgery;
mod harness;
mod laboratory;
mod leak;
mod limbs;
mod mutation;
mod security;
mod vectors;

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    match arguments.as_slice() {
        ["check", wasm, vectors] => check::run(wasm, vectors),
        ["export", directory] => export::run(directory),
        ["accept", wasm, public, proof] => export::accept(wasm, public, proof),
        _ => {
            eprintln!(
                "usage: bench check <verifier.wasm> <spec.json> | bench export <directory> | bench accept <verifier.wasm> <public.hex> <proof.hex>"
            );
            std::process::exit(2);
        }
    }
}

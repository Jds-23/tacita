mod envelopes;
mod pool;
mod scenario;
mod spec_vectors;
mod standards;
mod trees;

use std::time::Instant;

fn main() {
    let directory = std::env::args().nth(1).unwrap_or_else(|| "vectors".to_owned());
    let read = |name: &str| {
        let path = format!("{directory}/{name}");
        let text = std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path}: {error}"));
        serde_json::from_str(&text).unwrap_or_else(|error| panic!("{path}: {error}"))
    };
    let checks: [(&str, &dyn Fn() -> String); 9] = [
        ("spec vectors", &|| spec_vectors::run(&read("spec.json"))),
        ("ml-kem-768 acvp", &|| standards::ml_kem(&read("ml-kem-768.json"))),
        ("x-wing draft", &|| standards::x_wing(&read("xwing.json"))),
        ("hpke x-wing", &|| standards::hpke(&read("hpke-xwing.json"))),
        ("tree", &trees::run),
        ("envelopes", &envelopes::run),
        ("sequence and recovery", &scenario::sequence),
        ("tampering", &scenario::tampering),
        ("random operations", &scenario::random_operations),
    ];
    for (name, check) in checks {
        let start = Instant::now();
        let detail = check();
        println!("ok {name}: {detail} [{} ms]", start.elapsed().as_millis());
    }
    println!("client checks passed");
}

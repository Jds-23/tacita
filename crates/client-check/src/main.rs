mod command_line;
mod documents;
mod envelopes;
mod payments;
mod pool;
mod scenario;
mod service;
mod spec_vectors;
mod standards;
mod trees;

use std::time::Instant;

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if let [mode, binary, names @ ..] = arguments.as_slice()
        && mode == "command-line"
    {
        command_line::run(std::path::Path::new(binary), names);
        return;
    }
    let directory = std::env::args().nth(1).unwrap_or_else(|| "vectors".to_owned());
    let read = |name: &str| {
        let path = format!("{directory}/{name}");
        let text = std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path}: {error}"));
        serde_json::from_str(&text).unwrap_or_else(|error| panic!("{path}: {error}"))
    };
    let document = std::fs::read_to_string(format!("{directory}/../docs/api.md")).expect("docs/api.md");
    let checks: [(&str, &dyn Fn() -> String); 14] = [
        ("spec vectors", &|| spec_vectors::run(&read("spec.json"))),
        ("ml-kem-768 acvp", &|| standards::ml_kem(&read("ml-kem-768.json"))),
        ("x-wing draft", &|| standards::x_wing(&read("xwing.json"))),
        ("hpke x-wing", &|| standards::hpke(&read("hpke-xwing.json"))),
        ("api document", &|| documents::run(&document)),
        ("tree", &trees::run),
        ("envelopes", &envelopes::run),
        ("address vector", &|| envelopes::address_vector(&read("address.json"))),
        ("sequence and recovery", &scenario::sequence),
        ("tampering", &scenario::tampering),
        ("payment outcomes", &payments::outcomes),
        ("dishonest event sources", &payments::sources),
        ("random operations", &scenario::random_operations),
        ("real proofs", &scenario::real_proofs),
    ];
    for (name, check) in checks {
        let start = Instant::now();
        let detail = check();
        println!("ok {name}: {detail} [{} ms]", start.elapsed().as_millis());
    }
    if let Some(path) = std::env::args().nth(2) {
        let fixture = scenario::browser_fixture().to_string();
        std::fs::write(&path, fixture).unwrap_or_else(|error| panic!("{path}: {error}"));
    }
    println!("client checks passed");
}

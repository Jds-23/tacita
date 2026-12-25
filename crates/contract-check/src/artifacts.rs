use stub_verifier::STUB_MARKER;
use wasmparser::{Parser, Payload};

const POOL_FUNCTIONS: [&str; 18] = [
    "__constructor",
    "asset",
    "asset_count",
    "deposit",
    "held",
    "is_known_root",
    "is_spent",
    "leaves",
    "list_asset",
    "next_index",
    "root",
    "set_adapter",
    "set_deposits_paused",
    "set_swaps_paused",
    "swap",
    "transfer",
    "verifier",
    "withdraw",
];
const ADAPTER_FUNCTIONS: [&str; 3] = ["__constructor", "router", "swap"];
const LEDGER_MODULE: &str = "l";
const UPGRADE_IMPORTS: [&str; 2] = ["6", "j"];
const CODE_BYTES_LIMIT: usize = 131_072;

pub fn is_stub(wasm: &[u8]) -> bool {
    wasm.windows(STUB_MARKER.len())
        .any(|window| window == STUB_MARKER.as_bytes())
}

fn inspect(name: &str, wasm: &[u8], expected: &[&str]) {
    assert!(wasm.len() <= CODE_BYTES_LIMIT);
    let mut functions = Vec::new();
    for payload in Parser::new(0).parse_all(wasm) {
        match payload.expect("artifact is valid WASM") {
            Payload::ExportSection(section) => {
                for export in section {
                    let export = export.expect("export is valid");
                    if export.kind == wasmparser::ExternalKind::Func && export.name != "_" {
                        functions.push(export.name.to_owned());
                    }
                }
            }
            Payload::ImportSection(section) => {
                for import in section {
                    let import = import.expect("import is valid");
                    let is_upgrade = import.module == LEDGER_MODULE && UPGRADE_IMPORTS.contains(&import.name);
                    assert!(!is_upgrade, "{name} imports an upgrade function");
                }
            }
            _ => {}
        }
    }
    functions.sort();
    assert_eq!(functions, expected, "{name} exports");
    assert!(!is_stub(wasm), "{name} contains the stub");
    println!(
        "{name}: wasm_bytes={} functions={} no upgrade import, no stub",
        wasm.len(),
        functions.len()
    );
}

pub fn run(artifacts: &crate::world::Artifacts) {
    inspect("pool", &artifacts.pool, &POOL_FUNCTIONS);
    inspect("adapter", &artifacts.adapter, &ADAPTER_FUNCTIONS);
    assert!(is_stub(&artifacts.stub), "the stub carries its marker");
}

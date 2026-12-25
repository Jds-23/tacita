use std::fmt::Write;
use std::path::Path;

use spec::note::{EMPTY_LEAF, TREE_DEPTH, encode_digest, node};

fn main() {
    let mut table = String::from("[\n");
    let mut digest = EMPTY_LEAF;
    for _ in 0..=TREE_DEPTH {
        writeln!(table, "{:?},", encode_digest(&digest)).expect("strings accept writes");
        digest = node(&digest, &digest);
    }
    table.push(']');
    let directory = std::env::var("OUT_DIR").expect("cargo sets OUT_DIR");
    std::fs::write(Path::new(&directory).join("empty_subtrees.rs"), table).expect("OUT_DIR is writable");
    println!("cargo::rerun-if-changed=build.rs");
}

#![forbid(unsafe_code)]

mod faucet;
mod front;
mod http;
mod indexer;
mod ledger;
mod mock;
mod outage;
mod process;
mod relayer;
mod wallet;
mod world;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::world::{RPC_KEY, SECRETS, SHIPPED_DEPLOYMENT, Site, secret};

const STUB: &str = "stub_verifier";
const REAL: &str = "verifier";

fn collect_logs(directory: &Path, logs: &mut Vec<(PathBuf, String)>) {
    for entry in std::fs::read_dir(directory).expect("check directory") {
        let path = entry.expect("directory entry").path();
        let is_log = path.extension().is_some_and(|name| name == "log" || name == "errors");
        if path.is_dir() {
            collect_logs(&path, logs);
        } else if is_log {
            let text = std::fs::read_to_string(&path).expect("log is text");
            logs.push((path, text));
        }
    }
}

fn check_databases(root: &Path, secrets: &[(String, String)]) {
    let proofs: Vec<_> = secrets
        .iter()
        .filter(|(name, _)| name == "proof")
        .map(|(_, value)| api::encoding::decode_hex(value).expect("proof prefix"))
        .collect();
    let mut directories = vec![root.to_owned()];
    let mut count = 0;
    while let Some(directory) = directories.pop() {
        for entry in std::fs::read_dir(directory).expect("check directory") {
            let path = entry.expect("directory entry").path();
            if path.is_dir() {
                directories.push(path);
            } else if path.to_string_lossy().contains(".sqlite") {
                let bytes = std::fs::read(&path).expect("database file");
                let holds = |proof: &Vec<u8>| bytes.windows(proof.len()).any(|window| window == proof.as_slice());
                assert!(!proofs.iter().any(holds), "{} holds a proof", path.display());
                count += 1;
            }
        }
    }
    assert!(count > 0 && !proofs.is_empty());
}

fn check_secrecy(root: &Path) -> (usize, usize) {
    let mut texts = Vec::new();
    collect_logs(root, &mut texts);
    let count = texts.len();
    assert!(count > 0 && texts.iter().any(|(_, text)| text.contains("Succeeded")));
    texts.push((
        PathBuf::from("HTTP answers"),
        http::ANSWERS.lock().expect("answers").clone(),
    ));
    let secrets = SECRETS.lock().expect("secrets");
    for (path, text) in &texts {
        assert!(!text.contains("panicked"), "{} has a panic", path.display());
        for (name, value) in secrets.iter() {
            assert!(!text.contains(value), "{name} is in {}", path.display());
        }
    }
    check_databases(root, &secrets);
    for (path, text) in &texts[..count] {
        let addresses: BTreeSet<_> = text.split_whitespace().filter(|word| word.len() == 56).collect();
        assert!(addresses.len() <= 1, "{} names other accounts", path.display());
        let digest = text.split(|character: char| !character.is_ascii_hexdigit());
        assert!(
            digest.into_iter().all(|word| word.len() < 64),
            "{} names a digest",
            path.display()
        );
    }
    (secrets.len(), count)
}

async fn timed(name: &str, check: impl Future<Output = ()>) {
    let started = Instant::now();
    check.await;
    println!("{name} passed in {:.1} s", started.elapsed().as_secs_f32());
}

#[tokio::main]
async fn main() {
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        process::stop_all();
        hook(info);
    }));
    let root = PathBuf::from(std::env::args().nth(1).expect("usage: services-check <directory>"));
    secret("RPC key", RPC_KEY.to_owned());
    let site = async |name, verifier| Site::new(&root, name, verifier).await;
    tokio::join!(
        timed("startup", async {
            let mut site = site("startup", STUB).await;
            relayer::check_startup(&site).await;
            site.deployment = PathBuf::from(SHIPPED_DEPLOYMENT);
            relayer::check_shipped_files(&site).await;
        }),
        timed("requests", async {
            relayer::check_requests(&site("requests", STUB).await).await
        }),
        timed("trouble", async {
            relayer::check_trouble(&site("trouble", STUB).await).await
        }),
        timed("limits", async {
            relayer::check_limits(&site("limits", STUB).await).await
        }),
        timed("indexer", async { indexer::check(&site("indexer", STUB).await).await }),
        timed("outage start", async {
            outage::check_first_server(&mut site("outage-start", STUB).await).await
        }),
        timed("outage relayer", async {
            outage::check_relayer(&mut site("outage-relayer", STUB).await).await
        }),
        timed("outage indexer", async {
            outage::check_indexer(&mut site("outage-indexer", STUB).await).await
        }),
        timed("outage faucet", async {
            outage::check_faucet(&mut site("outage-faucet", STUB).await).await
        }),
        timed("faucet", async { faucet::check(&site("faucet", STUB).await).await }),
        timed("wallet", async { wallet::check(&site("wallet", REAL).await).await }),
    );
    let (secrets, logs) = check_secrecy(&root);
    println!("{secrets} secrets are absent from {logs} logs and every answer");
}

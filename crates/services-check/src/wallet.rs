use std::path::PathBuf;
use std::process::Stdio;

use crate::process::Service;
use crate::relayer::Setup;
use crate::world::{Key, Site, TOKEN, XLM, binary, secret};

const PASSPHRASE: &str = "a long enough passphrase";
const PRIVATE_MODE: u32 = 0o600;

struct Person<'a> {
    site: &'a Site,
    wallet: PathBuf,
    passphrase: PathBuf,
    indexer: String,
}

fn private_file(path: PathBuf, text: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(&path, text).expect("private file");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(PRIVATE_MODE)).expect("file mode");
    path
}

impl<'a> Person<'a> {
    fn new(site: &'a Site, name: &str, indexer: &Service) -> Self {
        Self {
            site,
            wallet: site.directory.join(name),
            passphrase: private_file(site.directory.join(format!("{name}-passphrase")), PASSPHRASE),
            indexer: indexer.url.clone(),
        }
    }

    async fn run(&self, arguments: &[&str]) -> String {
        let output = tokio::process::Command::new(binary("pqswap"))
            .arg("--deployment")
            .arg(&self.site.deployment)
            .arg("--wallet")
            .arg(&self.wallet)
            .arg("--passphrase-file")
            .arg(&self.passphrase)
            .args(["--rpc", &self.site.mock.url, "--indexer", &self.indexer])
            .args(arguments)
            .stdin(Stdio::null())
            .output()
            .await
            .expect("wallet runs");
        let errors = String::from_utf8_lossy(&output.stderr);
        let failures = self.site.mock.run(|ledger| ledger.failures.clone()).await;
        assert!(output.status.success(), "{arguments:?}: {errors} {failures:?}");
        String::from_utf8(output.stdout).expect("wallet prints text")
    }

    async fn create(&self) -> String {
        let text = self.run(&["init", "--show-seed"]).await;
        let seed = text
            .split_whitespace()
            .find(|word| word.starts_with("pqseed1"))
            .expect("seed is shown");
        secret("wallet seed", seed.to_owned());
        let viewing = self.run(&["export-viewing-key"]).await;
        secret("viewing key", viewing.trim().to_owned());
        seed.to_owned()
    }
}

pub async fn check(site: &Site) {
    let setup = Setup::new(site, "wallet", |_| {}).await;
    let relayer = setup.start(site).await;
    let database = site.directory.join("wallet.sqlite");
    let indexer = site.start_indexer(&database).await.expect("indexer starts");
    let (alice, bob) = (Person::new(site, "alice", &indexer), Person::new(site, "bob", &indexer));
    let seed = alice.create().await;
    bob.create().await;
    let account = private_file(site.directory.join("user-key"), &site.user.secret());
    let account = account.to_str().expect("path is text");
    alice.run(&["deposit", "XLM", "100", "--account-key", account]).await;
    alice.run(&["deposit", "XLM", "20", "--account-key", account]).await;

    let address = bob.run(&["address"]).await;
    let full = address
        .split_whitespace()
        .max_by_key(|word| word.len())
        .expect("address is shown");
    let address = private_file(site.directory.join("bob-address"), full);
    let address = format!("@{}", address.display());
    let delivery = ["--relayer", relayer.url.as_str(), "--max-fee", "1"];
    let send = [
        &["send", "XLM", "30", "--to", &address, "--memo", "private memo text"],
        &delivery[..],
    ];
    alice.run(&send.concat()).await;
    secret("memo", "private memo text".to_owned());
    let recipient = Key::new();
    let recipient_id = recipient.id();
    site.mock.run(move |ledger| ledger.fund(&recipient_id)).await;
    let before = site.balance(XLM, &recipient.address()).await;
    let address = recipient.address();
    let withdraw = [&["withdraw", "XLM", "10", "--to", &address], &delivery[..]];
    alice.run(&withdraw.concat()).await;
    let fee = setup.policy["fee_stroops"]["withdraw"].as_u64().expect("fee");
    assert_eq!(site.balance(XLM, &address).await, before + 100_000_000 - fee);
    let held = site.balance(TOKEN, &site.pool).await;
    let swap = [
        &["swap", "XLM", "5", "--into", "TUSDC", "--min-out", "9"],
        &delivery[..],
    ];
    bob.run(&swap.concat()).await;
    assert!(site.balance(TOKEN, &site.pool).await >= held + 90_000_000);

    let balance = alice.run(&["balance"]).await;
    let recovered = Person::new(site, "recovered", &indexer);
    let seed = private_file(site.directory.join("seed"), &seed);
    recovered
        .run(&["recover", "--seed-file", seed.to_str().expect("path is text")])
        .await;
    assert_eq!(recovered.run(&["balance"]).await, balance);
    assert!(balance.contains("80"), "{balance}");
    let failures = site.mock.run(|ledger| ledger.statistics.failed).await;
    assert_eq!(failures, 0);
    let largest = site
        .mock
        .run(|ledger| {
            let spends = ledger.closed.iter().filter(|closed| closed.bytes > 50_000);
            spends
                .map(|closed| (closed.bytes, closed.transaction.fee))
                .collect::<Vec<_>>()
        })
        .await;
    assert_eq!(largest.len(), 3, "three relayed spends");
    println!("real proofs, transaction bytes and fee limits in stroops: {largest:?}");
    relayer.kill().await;
    indexer.kill().await;
}

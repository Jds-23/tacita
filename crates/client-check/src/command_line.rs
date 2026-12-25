use std::fs::{File, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use client::address::Address;
use client::context::{PoolContext, StellarAddress};
use client::keys::{Keys, Seed, SpendKey};
use client::pending::MAXIMUM_EXPIRY_LEDGERS;
use client::wallet::Wallet;
use serde_json::json;

use crate::pool::{ADAPTER, OTHER_POOL, POOL, PoolError, SimulatedPool, VERIFIER};
use crate::service::{Authorization, ESCAPE, Relayer, Service, network};

const PASSPHRASE: &str = "Test SDF Network ; September 2015";
const PRIVATE_FILE: u32 = 0o600;
const PRIVATE_DIRECTORY: u32 = 0o700;
const START_LEDGER: u32 = 1_000;
const NOTE: u64 = 40;
const MERGES: usize = 5;
const SLOW_POLL_LEDGERS: u32 = 15;

struct Answer {
    is_success: bool,
    text: String,
}

struct Terminal {
    binary: PathBuf,
    directory: PathBuf,
    service: Service,
}

fn pool_context(pool: &str) -> PoolContext {
    PoolContext {
        network: network(PASSPHRASE).0,
        pool: StellarAddress::parse_contract(pool).expect("pool"),
        verifier: StellarAddress::parse_contract(VERIFIER).expect("verifier"),
    }
}

fn owner(seed: u8) -> (Wallet, SpendKey) {
    let context = pool_context(POOL);
    let keys = Keys::derive(&Seed::new([seed; 32]), &context);
    (Wallet::new(context, keys.viewing), keys.spend)
}

impl Terminal {
    fn new(binary: &Path, name: &str) -> Self {
        let mut pool = SimulatedPool::with_context(pool_context(POOL));
        pool.ledger = START_LEDGER;
        let (mut alice, _) = owner(1);
        for _ in 0..3 {
            let prepared = alice.prepare_deposit(1, NOTE).expect("deposit is valid");
            pool.deposit(&prepared.call).expect("deposit is accepted");
            pool.ledger += 1;
            alice
                .apply(&pool.batch(alice.next_index()))
                .expect("pool state is consistent");
        }
        let service = Service::start(pool);
        let directory = std::env::temp_dir().join(format!("pqswap-{name}-{}", std::process::id()));
        std::fs::create_dir(&directory).expect("fresh directory");
        std::fs::set_permissions(&directory, Permissions::from_mode(PRIVATE_DIRECTORY)).expect("mode");
        let terminal = Self {
            binary: std::path::absolute(binary).expect("path"),
            directory,
            service,
        };
        terminal.secret("passphrase", "a long enough passphrase");
        let deployment = json!({
            "network_passphrase": PASSPHRASE, "rpc_url": terminal.service.url, "pool": POOL, "verifier": VERIFIER,
            "adapter": ADAPTER, "deployed_ledger": 1,
            "assets": [{"id": 1, "code": "XLM", "contract": ADAPTER, "decimals": 0}],
        });
        terminal.secret("deployment.json", &deployment.to_string());
        terminal
    }

    fn secret(&self, name: &str, text: &str) -> PathBuf {
        let path = self.directory.join(name);
        std::fs::write(&path, text).expect("file");
        std::fs::set_permissions(&path, Permissions::from_mode(PRIVATE_FILE)).expect("mode");
        path
    }

    fn run(&self, wallet: &str, arguments: &[&str]) -> Answer {
        let output = Command::new(&self.binary)
            .arg("--deployment")
            .arg(self.directory.join("deployment.json"))
            .arg("--wallet")
            .arg(self.directory.join(wallet))
            .arg("--passphrase-file")
            .arg(self.directory.join("passphrase"))
            .args(arguments)
            .output()
            .expect("pqswap runs");
        let text = String::from_utf8_lossy(&[output.stdout, output.stderr].concat()).into_owned();
        assert!(!text.contains("panicked"), "{arguments:?}: {text}");
        assert!(!text.contains(ESCAPE), "{arguments:?}: {text:?}");
        Answer {
            is_success: output.status.success(),
            text,
        }
    }

    fn passes(&self, wallet: &str, arguments: &[&str], expected: &str) -> String {
        let answer = self.run(wallet, arguments);
        assert!(
            answer.is_success && answer.text.contains(expected),
            "{arguments:?} should print {expected:?}: {}",
            answer.text
        );
        answer.text
    }

    fn fails(&self, wallet: &str, arguments: &[&str], expected: &str) -> String {
        let answer = self.run(wallet, arguments);
        assert!(
            !answer.is_success && answer.text.contains(expected),
            "{arguments:?} should fail with {expected:?}: {}",
            answer.text
        );
        answer.text
    }

    fn recover(&self, wallet: &str, seed: u8) {
        let file = self.secret(&format!("seed-{wallet}"), &Seed::new([seed; 32]).to_text());
        let path = file.to_str().expect("path");
        self.passes(wallet, &["recover", "--seed-file", path], "address id");
    }

    fn settle(&self, wallet: &str) {
        self.service.state().pool.ledger += MAXIMUM_EXPIRY_LEDGERS + 1;
        self.passes(wallet, &["balance"], "");
    }

    fn open(&self, wallet: &str, seed: u8) {
        self.recover(wallet, seed);
        self.settle(wallet);
    }

    fn address(&self, wallet: &str) -> String {
        let text = self.passes(wallet, &["address"], "address id");
        text.lines().last().expect("address").to_owned()
    }

    fn receive(&self, seed: u8, amount: u64) {
        let (mut wallet, _) = owner(seed);
        let mut state = self.service.state();
        wallet.apply(&state.pool.batch(0)).expect("consistent");
        let prepared = wallet.prepare_deposit(1, amount).expect("deposit is valid");
        state.pool.deposit(&prepared.call).expect("deposit is accepted");
        state.pool.ledger += 1;
    }

    fn balance_of(&self, seed: u8) -> u128 {
        let (mut wallet, _) = owner(seed);
        wallet.apply(&self.service.state().pool.batch(0)).expect("consistent");
        wallet.balances().iter().map(|balance| balance.available).sum()
    }
}

fn payment_id(text: &str) -> String {
    let (_, rest) = text.split_once("--retry ").expect("a retry is suggested");
    rest.chars().take_while(char::is_ascii_hexdigit).collect()
}

fn refused_payment(terminal: &Terminal) {
    terminal.open("alice", 1);
    terminal.recover("bob", 2);
    let (to, url) = (terminal.address("bob"), terminal.service.url.clone());
    let send = ["send", "XLM", "30", "--to", &to, "--relayer", &url];
    terminal.service.state().relayer = Relayer::Refuses;
    let refusal = terminal.fails("alice", &send, "not confirmed");
    assert!(refusal.contains("may still be executed until ledger"), "{refusal}");
    let id = payment_id(&refusal);
    let balance = terminal.passes("alice", &["balance"], "80 XLM, 40 XLM pending");
    assert!(balance.contains(&id), "{balance}");
    terminal.service.state().relayer = Relayer::Executes;
    terminal.fails("alice", &send, "may still be executed");
    assert_eq!(terminal.service.state().received.len(), 1);
    let retry = [&send[..], &["--retry", &id]].concat();
    terminal.passes("alice", &retry, "sent 30 XLM");
    let mut state = terminal.service.state();
    let [withheld, landed] = state.received.as_slice() else {
        panic!("two calls were submitted");
    };
    let is_shared = |value| landed.spend().nullifiers.contains(value);
    assert!(withheld.spend().nullifiers.iter().any(is_shared));
    let withheld = state.pool.accept_proof(withheld).expect("well formed");
    assert_eq!(state.pool.spend(&withheld), Err(PoolError::Spent));
    drop(state);
    assert_eq!((terminal.balance_of(1), terminal.balance_of(2)), (90, 30));
    terminal.passes("alice", &["balance"], "90 XLM\n");
}

fn withheld_payment(terminal: &Terminal) {
    terminal.open("alice", 1);
    terminal.recover("bob", 2);
    let (to, url) = (terminal.address("bob"), terminal.service.url.clone());
    let send = ["send", "XLM", "30", "--to", &to, "--relayer", &url];
    terminal.service.state().relayer = Relayer::Refuses;
    assert!(!terminal.run("alice", &send).is_success);
    assert_eq!(terminal.service.state().received.len(), 1);
    terminal.receive(1, 30);
    terminal.service.state().relayer = Relayer::Executes;
    terminal.run("alice", &send);
    {
        let mut state = terminal.service.state();
        let withheld = state.pool.accept_proof(&state.received[0]).expect("well formed");
        let _ = state.pool.spend(&withheld);
        state.pool.ledger += 1;
    }
    assert_eq!(terminal.balance_of(2), 30, "one payment was asked for");
}

fn earlier_attempt(terminal: &Terminal) {
    terminal.open("alice", 1);
    terminal.recover("bob", 2);
    let (to, url) = (terminal.address("bob"), terminal.service.url.clone());
    let send = ["send", "XLM", "30", "--to", &to, "--relayer", &url];
    terminal.service.state().relayer = Relayer::Refuses;
    let id = payment_id(&terminal.fails("alice", &send, "not confirmed"));
    terminal.service.state().relayer = Relayer::ExecutesEarlierLater;
    let retry = [&send[..], &["--retry", &id]].concat();
    terminal.fails("alice", &retry, "probably an earlier attempt of the payment");
    assert_eq!(terminal.service.state().received.len(), 2);
    assert_eq!((terminal.balance_of(1), terminal.balance_of(2)), (90, 30));
    terminal.passes("alice", &["balance"], "90 XLM\n");
}

fn landed_during_retry(terminal: &Terminal) {
    pays_once(terminal, Relayer::LandsFirst, &[]);
}

fn landed_before_retry_expired(terminal: &Terminal) {
    pays_once(terminal, Relayer::LandsFirstAfterExpiry, &[]);
}

fn first_attempt_outlives_retry(terminal: &Terminal) {
    pays_once(terminal, Relayer::OutlivesRetry, &["--separate"]);
}

fn merge_landed_during_retry(terminal: &Terminal) {
    terminal.open("alice", 1);
    terminal.recover("bob", 2);
    let (to, url) = (terminal.address("bob"), terminal.service.url.clone());
    let merge = ["send", "XLM", "110", "--merge", "--to", &to, "--relayer", &url];
    terminal.service.state().relayer = Relayer::LandsFirst;
    terminal.passes("alice", &merge, "sent 110 XLM");
    assert_eq!(terminal.service.state().received.len(), 3);
    assert_eq!((terminal.balance_of(1), terminal.balance_of(2)), (10, 110));
}

fn pays_once(terminal: &Terminal, relayer: Relayer, options: &[&str]) {
    terminal.open("alice", 1);
    terminal.recover("bob", 2);
    let (to, url) = (terminal.address("bob"), terminal.service.url.clone());
    let send = ["send", "XLM", "30", "--to", &to, "--relayer", &url];
    terminal.service.state().relayer = relayer;
    let answer = terminal.run("alice", &[&send[..], options].concat());
    {
        let mut state = terminal.service.state();
        let first = state.pool.accept_proof(&state.received[0]).expect("well formed");
        let _ = state.pool.spend(&first);
        state.pool.ledger += 1;
    }
    assert_eq!(terminal.balance_of(2), 30, "one payment was asked for: {}", answer.text);
    assert!(
        answer.is_success && answer.text.contains("sent 30 XLM"),
        "{}",
        answer.text
    );
    terminal.passes("alice", &["balance"], "90 XLM\n");
}

fn contradicted_payment(terminal: &Terminal) {
    terminal.open("alice", 1);
    terminal.recover("bob", 2);
    let (to, url) = (terminal.address("bob"), terminal.service.url.clone());
    let send = ["send", "XLM", "30", "--to", &to, "--relayer", &url];
    {
        let mut state = terminal.service.state();
        state.relayer = Relayer::LandsAndDenies;
        state.falsified = true;
    }
    let answer = terminal.run("alice", &send);
    assert_eq!(terminal.balance_of(2), 30, "one payment was asked for: {}", answer.text);
    assert!(
        !answer.is_success && answer.text.contains("Do not pay again"),
        "{}",
        answer.text
    );
}

fn expired_payment(terminal: &Terminal) {
    terminal.open("alice", 1);
    terminal.recover("bob", 2);
    let (to, url) = (terminal.address("bob"), terminal.service.url.clone());
    let send = ["send", "XLM", "30", "--to", &to, "--relayer", &url];
    terminal.service.state().relayer = Relayer::Refuses;
    assert!(!terminal.run("alice", &send).is_success);
    let expiry = terminal.service.state().received[0].spend().expiry_ledger;
    terminal.service.state().pool.ledger = expiry;
    terminal.passes("alice", &["balance"], "40 XLM pending");
    terminal.service.state().pool.ledger = expiry + 1;
    terminal.passes("alice", &["balance"], "no longer can be");
    terminal.service.state().relayer = Relayer::Executes;
    terminal.passes("alice", &send, "sent 30 XLM");
    assert_eq!(terminal.balance_of(2), 30);
}

fn false_confirmation(terminal: &Terminal) {
    terminal.open("alice", 1);
    terminal.recover("bob", 2);
    let (to, url) = (terminal.address("bob"), terminal.service.url.clone());
    let send = ["send", "XLM", "30", "--to", &to, "--relayer", &url];
    terminal.service.state().relayer = Relayer::Lies;
    terminal.service.state().ledgers_per_view = SLOW_POLL_LEDGERS;
    let text = terminal.fails("alice", &send, "submitted, not confirmed");
    assert!(!text.contains("sent 30"), "{text}");
    terminal.service.state().ledgers_per_view = 0;
    terminal.passes("alice", &["balance"], "40 XLM pending");
}

fn denied_success(terminal: &Terminal) {
    terminal.open("alice", 1);
    terminal.recover("bob", 2);
    let (to, url) = (terminal.address("bob"), terminal.service.url.clone());
    let send = ["send", "XLM", "30", "--to", &to, "--relayer", &url];
    terminal.service.state().relayer = Relayer::ExecutesAndRefuses;
    terminal.passes("alice", &send, "sent 30 XLM");
    assert_eq!(terminal.balance_of(2), 30);
}

fn refused_merges(terminal: &Terminal) {
    terminal.open("alice", 1);
    terminal.recover("bob", 2);
    let (to, url) = (terminal.address("bob"), terminal.service.url.clone());
    let merge = ["send", "XLM", "110", "--merge", "--to", &to, "--relayer", &url];
    terminal.service.state().relayer = Relayer::Refuses;
    for _ in 0..MERGES {
        terminal.fails("alice", &merge, "");
        terminal.settle("alice");
    }
    let mut id = payment_id(&terminal.fails("alice", &merge, "not confirmed"));
    for _ in 0..MERGES {
        let retry = [&merge[..], &["--retry", &id]].concat();
        id = payment_id(&terminal.fails("alice", &retry, "not confirmed"));
    }
    terminal.service.state().relayer = Relayer::Executes;
    let retry = [&merge[..], &["--retry", &id]].concat();
    terminal.passes("alice", &retry, "sent 110 XLM");
    assert_eq!((terminal.balance_of(1), terminal.balance_of(2)), (10, 110));
}

fn restored_wallets(terminal: &Terminal) {
    terminal.recover("alice", 1);
    terminal.recover("bob", 2);
    let (to, url) = (terminal.address("bob"), terminal.service.url.clone());
    let send = ["send", "XLM", "30", "--to", &to, "--relayer", &url];
    terminal.fails("alice", &send, "this wallet was restored");
    assert!(terminal.service.state().received.is_empty());
    terminal.settle("alice");
    let vault = terminal.directory.join("alice/vault.json");
    let backup = terminal.directory.join("backup");
    std::fs::copy(&vault, &backup).expect("backup");
    terminal.service.state().relayer = Relayer::Refuses;
    terminal.fails("alice", &send, "not confirmed");
    std::fs::copy(&backup, &vault).expect("restore");
    terminal.service.state().relayer = Relayer::Executes;
    terminal.fails("alice", &send, "this wallet was restored");
    assert_eq!(terminal.service.state().received.len(), 1);
    let lock = File::open(terminal.directory.join("alice/lock")).expect("lock");
    lock.try_lock().expect("free lock");
    terminal.fails("alice", &send, "another pqswap process");
    lock.unlock().expect("unlock");
    let separate = [&send[..], &["--separate"]].concat();
    terminal.passes("alice", &separate, "sent 30 XLM");
}

fn lying_indexer(terminal: &Terminal) {
    terminal.open("alice", 1);
    terminal.recover("bob", 2);
    let (to, url) = (terminal.address("bob"), terminal.service.url.clone());
    let send = ["send", "XLM", "30", "--to", &to, "--relayer", &url];
    terminal.passes("alice", &send, "sent 30 XLM");
    let indexed = |command: &'static str| ["--indexer", &url, command].map(str::to_owned);
    let run = |arguments: [String; 3], expected: &str| {
        let arguments = arguments.each_ref().map(String::as_str);
        terminal.passes("bob", &arguments, expected)
    };
    {
        let mut state = terminal.service.state();
        state.hidden = true;
        state.pool.ledger += 10;
        state.oldest_ledger = state.pool.ledger - 1;
    }
    run(indexed("balance"), "no funds");
    let cache = terminal.directory.join(format!("bob/chain-{POOL}.json"));
    let before = std::fs::read(&cache).expect("cache");
    terminal.fails("bob", &["rescan"], "use --indexer");
    assert_eq!(std::fs::read(&cache).expect("cache"), before);
    terminal.service.state().oldest_ledger = 0;
    run(indexed("balance"), "no funds");
    run(indexed("rescan"), "30 XLM");
    terminal.passes("bob", &["balance"], "30 XLM");
}

fn deposits(terminal: &Terminal) {
    terminal.open("alice", 1);
    let key = stellar_strkey::ed25519::PrivateKey([9; 32]);
    let text: &str = &key.as_unredacted().to_string();
    let file = terminal.secret("key", text);
    let path = file.to_str().expect("path");
    let deposit = ["deposit", "XLM", "25", "--account-key", path];
    for kind in [
        Authorization::LargerTransfer,
        Authorization::ExtraTransfer,
        Authorization::NestedCall,
        Authorization::Missing,
    ] {
        terminal.service.state().authorization = kind;
        terminal.fails("alice", &deposit, "authoriz");
        assert_eq!(terminal.service.state().sent, 0);
    }
    terminal.service.state().authorization = Authorization::Expected;
    terminal.passes("alice", &deposit, "deposited 25 XLM");
    assert_eq!(terminal.service.state().sent, 1);
    terminal.passes("alice", &["balance"], "145 XLM");
    let to = terminal.address("alice");
    let direct = ["send", "XLM", "30", "--to", &to, "--account-key", path];
    terminal.fails("alice", &direct, "transfer would fail");
    let balance = terminal.passes("alice", &["balance"], "145 XLM");
    assert!(!balance.contains("pending"), "{balance}");
}

fn foreign_addresses(terminal: &Terminal) {
    terminal.open("alice", 1);
    let elsewhere = pool_context(OTHER_POOL);
    let keys = Keys::derive(&Seed::new([2; 32]), &elsewhere);
    let to = Address::derive(&keys.viewing, &elsewhere).to_text();
    let send = ["send", "XLM", "30", "--to", &to, "--relayer", &terminal.service.url];
    terminal.fails("alice", &send, "belongs to another pool");
    assert!(terminal.service.state().received.is_empty());
}

fn terminal_escapes(terminal: &Terminal) {
    terminal.recover("alice", 1);
    terminal.service.state().poisoned = true;
    terminal.fails("alice", &["sync"], "trust me");
}

pub fn run(binary: &Path, names: &[String]) {
    let checks: [(&str, fn(&Terminal)); 17] = [
        ("withheld-payment", withheld_payment),
        ("refused-payment", refused_payment),
        ("earlier-attempt", earlier_attempt),
        ("landed-during-retry", landed_during_retry),
        ("landed-before-retry-expired", landed_before_retry_expired),
        ("first-attempt-outlives-retry", first_attempt_outlives_retry),
        ("merge-landed-during-retry", merge_landed_during_retry),
        ("contradicted-payment", contradicted_payment),
        ("expired-payment", expired_payment),
        ("false-confirmation", false_confirmation),
        ("denied-success", denied_success),
        ("refused-merges", refused_merges),
        ("restored-wallets", restored_wallets),
        ("lying-indexer", lying_indexer),
        ("deposits", deposits),
        ("foreign-addresses", foreign_addresses),
        ("terminal-escapes", terminal_escapes),
    ];
    for (name, check) in checks {
        if !names.is_empty() && !names.iter().any(|wanted| wanted == name) {
            continue;
        }
        let terminal = Terminal::new(binary, name);
        check(&terminal);
        std::fs::remove_dir_all(&terminal.directory).expect("cleanup");
        println!("ok cli {name}");
    }
}

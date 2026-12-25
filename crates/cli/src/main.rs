#![forbid(unsafe_code)]

mod amount;
mod chain;
mod deployment;
mod files;
mod http;
mod rpc;
mod session;
mod vault;

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, Result, bail, ensure};
use api::encoding::{Hex32, decode_hex_array, encode_hex};
use api::relayer::QuoteRequest;
use clap::{Args, Parser, Subcommand};
use client::address::Address;
use client::context::{PoolContext, StellarAddress};
use client::history::{HistoryEntry, HistoryKind, memo_from_text, memo_to_text, printable};
use client::keys::Seed;
use client::pending::{Intent, minutes_until};
use client::request::{RequestError, SwapOrder};
use client::select::Selection;
use zeroize::Zeroizing;

use crate::chain::Chain;
use crate::deployment::Deployment;
use crate::files::{Home, read_secret};
use crate::rpc::Receipt;
use crate::session::{Account, Outcome, Relayer, Route, Session};
use crate::vault::{Vault, passphrase, random_seed};

const DEFAULT_HOME: &str = ".pqswap";

#[derive(Parser)]
#[command(
    name = "pqswap",
    version,
    about = "Post-quantum shielded wallet, unaudited, Stellar testnet only"
)]
struct Arguments {
    #[arg(long, global = true, help = "Wallet directory, ~/.pqswap by default")]
    wallet: Option<PathBuf>,
    #[arg(long, global = true, default_value = "deployments/testnet.json")]
    deployment: PathBuf,
    #[arg(long, global = true, help = "File with the wallet passphrase, prompted if absent")]
    passphrase_file: Option<PathBuf>,
    #[arg(long, global = true, help = "Stellar RPC URL instead of the one in the deployment")]
    rpc: Option<String>,
    #[arg(
        long,
        global = true,
        help = "Indexer URL, needed when events are older than RPC keeps"
    )]
    indexer: Option<String>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Args)]
struct Delivery {
    #[arg(long, help = "Relayer URL")]
    relayer: Option<String>,
    #[arg(
        long,
        default_value = "0",
        help = "Highest relayer fee to accept, in the asset spent"
    )]
    max_fee: String,
    #[arg(long, help = "File with the S... key that submits and pays without a relayer")]
    account_key: Option<PathBuf>,
    #[arg(long, help = "Merge notes first when two are not enough")]
    merge: bool,
    #[arg(
        long,
        value_name = "ID",
        conflicts_with = "separate",
        help = "Try an unresolved payment again. It spends a note of the first attempt, so only one can be executed"
    )]
    retry: Option<String>,
    #[arg(
        long,
        help = "Pay in addition to every unresolved payment. All of them may be executed"
    )]
    separate: bool,
}

#[derive(Subcommand)]
enum Command {
    #[command(about = "Create a wallet with a new random seed")]
    Init {
        #[arg(long, help = "Print the seed for backup")]
        show_seed: bool,
    },
    #[command(about = "Restore a wallet from its seed and sync it")]
    Recover {
        #[arg(long, help = "File with the seed, prompted if absent")]
        seed_file: Option<PathBuf>,
    },
    #[command(about = "Print the address ID and the full address")]
    Address,
    #[command(about = "Download pool events and check them against the root on chain")]
    Sync,
    #[command(about = "Forget the local chain copy and download everything again, from RPC where it still has it")]
    Rescan,
    #[command(about = "Show balances")]
    Balance,
    #[command(about = "Move public tokens into the pool")]
    Deposit {
        asset: String,
        amount: String,
        #[arg(long, help = "File with the S... key that owns the tokens")]
        account_key: PathBuf,
    },
    #[command(about = "Send privately to another address")]
    Send {
        asset: String,
        amount: String,
        #[arg(long, help = "Full address, or @file")]
        to: String,
        #[arg(long, help = "Address ID to check the address against")]
        id: Option<String>,
        #[arg(long, default_value = "")]
        memo: String,
        #[command(flatten)]
        delivery: Delivery,
    },
    #[command(about = "Move tokens out to a public Stellar address, which receives the amount minus the fee")]
    Withdraw {
        asset: String,
        amount: String,
        #[arg(long)]
        to: String,
        #[command(flatten)]
        delivery: Delivery,
    },
    #[command(about = "Trade on the public exchange into a new private note")]
    Swap {
        asset: String,
        amount: String,
        #[arg(long)]
        into: String,
        #[arg(long, help = "Smallest output to accept")]
        min_out: String,
        #[arg(long, help = "Assets to trade through, in order")]
        via: Vec<String>,
        #[command(flatten)]
        delivery: Delivery,
    },
    #[command(about = "List past activity")]
    History,
    #[command(about = "Print the key that reveals everything but cannot spend")]
    ExportViewingKey,
    #[command(about = "Print the seed, which can spend everything")]
    ExportSeed {
        #[arg(long, help = "Confirm that nobody else can see the screen")]
        reveal: bool,
    },
}

fn main() -> ExitCode {
    match start() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            for (depth, cause) in error.chain().enumerate() {
                let prefix = if depth == 0 { "Error: " } else { "  caused by: " };
                for line in cause.to_string().lines() {
                    eprintln!("{prefix}{}", printable(line));
                }
            }
            match error.downcast_ref::<RequestError>() {
                Some(RequestError::Unresolved { id, .. }) => eprintln!(
                    "Use --retry {} to try that payment again, or --separate to pay in addition to it.",
                    encode_hex(&id.0)
                ),
                Some(RequestError::Restored { .. }) => {
                    eprintln!("Use --separate if you made no payment with this seed in the last minutes.");
                }
                Some(RequestError::NeedsConsolidation { .. }) => eprintln!("Use --merge to do that automatically."),
                _ => {}
            }
            ExitCode::FAILURE
        }
    }
}

fn start() -> Result<()> {
    let arguments = Arguments::parse();
    let deployment = Deployment::read(&arguments.deployment)?;
    let directory = match &arguments.wallet {
        Some(directory) => directory.clone(),
        None => std::env::home_dir()
            .context("no home directory, use --wallet")?
            .join(DEFAULT_HOME),
    };
    let home = Home::open(&directory)?;
    let vault = open_vault(&arguments, &home)?;
    let chain = Chain::new(&deployment, arguments.rpc.as_deref(), arguments.indexer.as_deref())?;
    let session = Session::open(&home, chain, vault)?;
    run(arguments.command, session, &deployment)
}

fn open_vault(arguments: &Arguments, home: &Home) -> Result<Vault> {
    let file = arguments.passphrase_file.as_deref();
    let is_new = matches!(arguments.command, Command::Init { .. } | Command::Recover { .. });
    ensure!(
        !is_new || !Vault::exists(home)?,
        "this directory already holds a wallet"
    );
    let seed = match &arguments.command {
        Command::Init { .. } => random_seed()?,
        Command::Recover { seed_file } => {
            let text = match seed_file {
                Some(path) => read_secret(path)?,
                None => Zeroizing::new(rpassword::prompt_password("Seed: ")?),
            };
            Seed::from_text(&text)?
        }
        _ => return Vault::open(home, &passphrase(file, false)?),
    };
    let is_restored = matches!(arguments.command, Command::Recover { .. });
    Vault::create(home, seed, &passphrase(file, true)?, is_restored)
}

fn run(command: Command, mut session: Session, deployment: &Deployment) -> Result<()> {
    match command {
        Command::Init { show_seed } => {
            println!("address id  {}", encode_hex(session.wallet.address().id()));
            if show_seed {
                eprintln!("Anyone with this seed can spend your funds. Write it down and keep it offline.");
                println!("seed        {}", *session.vault.seed.to_text());
            } else {
                eprintln!("The seed exists only in this encrypted wallet. Without a backup it cannot be recovered.");
            }
        }
        Command::Recover { .. } => {
            session.sync()?;
            println!("address id  {}", encode_hex(session.wallet.address().id()));
            print_balances(&session, deployment);
        }
        Command::Address => {
            println!("address id  {}", encode_hex(session.wallet.address().id()));
            println!("{}", session.wallet.address().to_text());
        }
        Command::Sync => {
            session.sync()?;
            let wallet = &session.wallet;
            println!("synced to ledger {}, {} leaves", wallet.ledger(), wallet.next_index());
        }
        Command::Rescan => {
            session.rescan()?;
            let wallet = &session.wallet;
            println!(
                "rescanned to ledger {}, {} leaves",
                wallet.ledger(),
                wallet.next_index()
            );
            print_balances(&session, deployment);
        }
        Command::Balance => {
            session.sync()?;
            print_balances(&session, deployment);
        }
        Command::Deposit {
            asset,
            amount,
            account_key,
        } => {
            let asset = deployment.asset(&asset)?;
            let units = amount::parse(&amount, asset.decimals)?;
            let account = Account::parse(&read_secret(&account_key)?)?;
            let receipt = session.deposit(&account, asset.id, units)?;
            println!("deposited {}", deployment.describe(asset.id, u128::from(units)));
            print_receipt(&receipt);
        }
        Command::Send {
            asset,
            amount,
            to,
            id,
            memo,
            delivery,
        } => {
            let asset = deployment.asset(&asset)?;
            let units = amount::parse(&amount, asset.decimals)?;
            let recipient = read_address(&to, id.as_deref(), session.wallet.context())?;
            let memo = memo_from_text(&memo).context("memo is longer than 36 bytes")?;
            let route = route(&delivery, 0)?;
            let intent = merge(&mut session, &route, &delivery, (asset.id, units))?;
            let outcome = session.spend(&route, &QuoteRequest::Transfer, intent, |wallet, spend, terms| {
                wallet.prepare_transfer(spend, &recipient, (asset.id, units), &memo, terms)
            })?;
            println!(
                "sent {} to {}",
                deployment.describe(asset.id, u128::from(units)),
                encode_hex(recipient.id())
            );
            print_outcome(&outcome, deployment, asset.id);
        }
        Command::Withdraw {
            asset,
            amount,
            to,
            delivery,
        } => {
            let asset = deployment.asset(&asset)?;
            let units = amount::parse(&amount, asset.decimals)?;
            let recipient = StellarAddress::parse(&to)?;
            let route = route(&delivery, amount::parse(&delivery.max_fee, asset.decimals)?)?;
            let intent = merge(&mut session, &route, &delivery, (asset.id, units))?;
            warn_about_crowd(&session, deployment, asset.id);
            let request = QuoteRequest::Withdraw { asset: asset.id };
            let outcome = session.spend(&route, &request, intent, |wallet, spend, terms| {
                wallet.prepare_withdraw(spend, (asset.id, units), &recipient, terms)
            })?;
            let received = u128::from(units - outcome.fee);
            println!("withdrew {} to {recipient}", deployment.describe(asset.id, received));
            print_outcome(&outcome, deployment, asset.id);
        }
        Command::Swap {
            asset,
            amount,
            into,
            min_out,
            via,
            delivery,
        } => {
            let sold = deployment.asset(&asset)?;
            let bought = deployment.asset(&into)?;
            let units = amount::parse(&amount, sold.decimals)?;
            let mut route_bytes = Vec::new();
            let middle = via
                .iter()
                .map(|name| deployment.asset(name))
                .collect::<Result<Vec<_>>>()?;
            for hop in core::iter::once(sold).chain(middle).chain([bought]) {
                let contract = stellar_strkey::Contract::from_string(&hop.contract).context("token address")?;
                route_bytes.extend_from_slice(&contract.0);
            }
            let order = SwapOrder {
                adapter: StellarAddress::parse_contract(&deployment.adapter)?,
                asset_out: bought.id,
                minimum_out: amount::parse(&min_out, bought.decimals)?,
                route: route_bytes,
            };
            let route = route(&delivery, amount::parse(&delivery.max_fee, sold.decimals)?)?;
            let intent = merge(&mut session, &route, &delivery, (sold.id, units))?;
            warn_about_crowd(&session, deployment, sold.id);
            let request = QuoteRequest::Swap { asset: sold.id };
            let outcome = session.spend(&route, &request, intent, |wallet, spend, terms| {
                wallet.prepare_swap(spend, (sold.id, units), &order, terms)
            })?;
            let entry = session
                .wallet
                .history()
                .iter()
                .find(|entry| entry.first_leaf == outcome.landing.first_leaf)
                .context("the swap is missing from history")?;
            println!("{}", describe(entry, deployment));
            print_outcome(&outcome, deployment, sold.id);
        }
        Command::History => {
            session.sync()?;
            for entry in session.wallet.history() {
                println!(
                    "{:>9}  {}  {}",
                    entry.ledger,
                    describe(entry, deployment),
                    encode_hex(&entry.transaction)
                );
            }
        }
        Command::ExportSeed { reveal } => {
            eprintln!(
                "Anyone who sees this seed can spend all your funds, now and later. Never type it into a website or send it to anyone."
            );
            ensure!(reveal, "add --reveal to print the seed");
            println!("{}", *session.vault.seed.to_text());
        }
        Command::ExportViewingKey => {
            eprintln!("This key reveals every past and future note, permanently. It cannot spend.");
            println!("{}", *session.wallet.viewing().to_text(session.wallet.context()));
        }
    }
    Ok(())
}

fn read_address(text: &str, id: Option<&str>, context: &PoolContext) -> Result<Address> {
    let address = match text.strip_prefix('@') {
        Some(path) => {
            let text = std::fs::read_to_string(path).with_context(|| format!("cannot read {path}"))?;
            Address::from_text(&text, context)?
        }
        None => Address::from_text(text, context)?,
    };
    match id {
        Some(id) => {
            let expected: [u8; 32] = decode_hex_array(id).context("address ID")?;
            ensure!(*address.id() == expected, "the address does not match this ID");
        }
        None => eprintln!(
            "Compare this address ID with the recipient over another channel: {}",
            encode_hex(address.id())
        ),
    }
    Ok(address)
}

fn route(delivery: &Delivery, maximum_fee: u64) -> Result<Route> {
    match (&delivery.relayer, &delivery.account_key) {
        (Some(url), None) => Ok(Route::Relayed(Relayer::new(url, maximum_fee)?)),
        (None, Some(path)) => {
            eprintln!("Without a relayer this Stellar account is publicly linked to the spend.");
            Ok(Route::Direct(Account::parse(&read_secret(path)?)?))
        }
        _ => bail!("choose either --relayer or --account-key"),
    }
}

fn intent(delivery: &Delivery) -> Result<Intent> {
    match &delivery.retry {
        Some(id) => Ok(Intent::Retry {
            id: Hex32(decode_hex_array(id).context("payment ID")?),
        }),
        None if delivery.separate => Ok(Intent::Separate),
        None => Ok(Intent::New),
    }
}

fn merge(session: &mut Session, route: &Route, delivery: &Delivery, funds: (u32, u64)) -> Result<Intent> {
    let intent = intent(delivery)?;
    if !delivery.merge {
        return Ok(intent);
    }
    session.sync()?;
    if let Selection::Consolidate { transfers, .. } = session.wallet.select(funds.0, funds.1, &intent)? {
        eprintln!("Merging notes with {transfers} transfers first.");
        let (outcomes, intent) = session.merge(route, funds, intent)?;
        for outcome in outcomes {
            print_receipt(&outcome.receipt);
        }
        return Ok(intent);
    }
    Ok(intent)
}

fn warn_about_crowd(session: &Session, deployment: &Deployment, asset: u32) {
    let code = deployment
        .assets
        .iter()
        .find(|listed| listed.id == asset)
        .map_or("this asset", |listed| listed.code.as_str());
    eprintln!(
        "At most {} public {code} deposits and swap outputs can hide this spend. The amount is public; unusual amounts identify you.",
        session.wallet.anonymity_upper_bound(asset)
    );
}

fn print_balances(session: &Session, deployment: &Deployment) {
    let balances = session.wallet.balances();
    if balances.is_empty() {
        println!("no funds");
    }
    for balance in balances {
        let available = deployment.describe(balance.asset, balance.available);
        if balance.pending == 0 {
            println!("{available}");
        } else {
            let pending = deployment.describe(balance.asset, balance.pending);
            println!("{available}, {pending} pending");
        }
    }
    let ledger = session.wallet.ledger();
    for spend in session.wallet.unresolved() {
        println!(
            "unresolved   {} until ledger {}, about {} minutes",
            encode_hex(&spend.id.0),
            spend.expiry_ledger,
            minutes_until(spend.expiry_ledger, ledger)
        );
    }
}

fn print_receipt(receipt: &Receipt) {
    println!("transaction  {}", encode_hex(&receipt.hash));
    println!(
        "ledger       {}, final after {} ms",
        receipt.ledger,
        receipt.wait.as_millis()
    );
    if let Some(fee) = receipt.fee_stroops {
        println!("network fee  {fee} stroops");
    }
    if let (Some(instructions), Some(bytes)) = (receipt.instructions, receipt.bytes) {
        println!("resources    {instructions} instructions, {bytes} bytes");
    }
}

fn print_outcome(outcome: &Outcome, deployment: &Deployment, asset: u32) {
    print_receipt(&outcome.receipt);
    println!("relayer fee  {}", deployment.describe(asset, u128::from(outcome.fee)));
    println!(
        "proof        {} bytes in {} ms",
        outcome.proof_bytes,
        outcome.proving.as_millis()
    );
}

fn describe(entry: &HistoryEntry, deployment: &Deployment) -> String {
    let show = |asset: &u32, amount: &u64| deployment.describe(*asset, u128::from(*amount));
    match &entry.kind {
        HistoryKind::Deposited { asset, amount } => format!("deposited {}", show(asset, amount)),
        HistoryKind::Received { asset, amount, memo } => {
            let memo = memo_to_text(memo);
            let note = if memo.is_empty() {
                String::new()
            } else {
                format!(", memo {memo:?}")
            };
            format!("received {}{note}", show(asset, amount))
        }
        HistoryKind::Sent {
            asset,
            amount,
            recipient,
        } => format!("sent {} to {}", show(asset, amount), encode_hex(recipient)),
        HistoryKind::Consolidated { asset, amount } => format!("merged notes into {}", show(asset, amount)),
        HistoryKind::Withdrawn {
            asset,
            withdrawal,
            fee,
            recipient,
        } => format!(
            "withdrew {} to {recipient}, fee {}",
            show(asset, &withdrawal.saturating_sub(*fee)),
            show(asset, fee)
        ),
        HistoryKind::Swapped {
            asset_in,
            asset_out,
            withdrawal,
            fee,
            got,
        } => format!(
            "swapped {} for {}, fee {}",
            show(asset_in, &withdrawal.saturating_sub(*fee)),
            show(asset_out, got),
            show(asset_in, fee)
        ),
        HistoryKind::Unresolved { asset, spent } => {
            format!("spent {} with outputs that could not be read", show(asset, spent))
        }
    }
}

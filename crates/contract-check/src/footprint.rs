use std::rc::Rc;

use hostile::HostileClient;
use soroban_env_host::budget::Budget;
use soroban_env_host::e2e_invoke::{
    RecordingInvocationAuthMode, RecordingInvocationAuthParams, TtlLedgerEntryMeta, invoke_host_function,
    invoke_host_function_in_recording_mode,
};
use soroban_sdk::testutils::Ledger as _;
use soroban_sdk::xdr::{
    AccountId, HostFunction, InvokeContractArgs, LedgerEntry, LedgerKey, Limits, PublicKey, ReadXdr, ScAddress, ScVal,
    SorobanAuthorizationEntry, SorobanResources, Uint256, WriteXdr,
};
use soroban_sdk::{Address, Env, IntoVal, TryIntoVal, Val, Vec as HostVec};

use crate::world::*;

const FUNDS: u64 = 1_000_000;
const WITHDRAWAL: u64 = 10_000;
const MINIMUM: u64 = 15_000;
const PRICE_MOVE: i128 = 3_000;
const ADVERSE_MOVE: i128 = 6_000;
const SOURCE: [u8; 32] = [7; 32];
const SOURCE_TEXT: &str = "GADQOBYHA4DQOBYHA4DQOBYHA4DQOBYHA4DQOBYHA4DQOBYHA4DQOZPI";
const PRNG_SEED: [u8; 32] = [1; 32];

struct Recorded {
    function: HostFunction,
    resources: SorobanResources,
    auth: Vec<SorobanAuthorizationEntry>,
    value: ScVal,
}

fn source() -> AccountId {
    AccountId(PublicKey::PublicKeyTypeEd25519(Uint256(SOURCE)))
}

fn call(env: &Env, pool: &Address, name: &str, arguments: HostVec<Val>) -> HostFunction {
    let args: Vec<ScVal> = arguments
        .iter()
        .map(|argument| argument.try_into_val(env).expect("argument converts"))
        .collect();
    HostFunction::InvokeContract(InvokeContractArgs {
        contract_address: ScAddress::from(pool),
        function_name: name.try_into().expect("function name fits"),
        args: args.try_into().expect("arguments fit"),
    })
}

fn record(world: &World, function: HostFunction) -> Recorded {
    let budget = Budget::default();
    let result = invoke_host_function_in_recording_mode(
        &budget,
        false,
        &function,
        &source(),
        RecordingInvocationAuthMode::Recording(RecordingInvocationAuthParams {
            disable_non_root_auth: true,
            use_address_v2: true,
        }),
        world.env.ledger().get(),
        Rc::new(world.env.to_ledger_snapshot()),
        PRNG_SEED,
        &mut Vec::new(),
    )
    .expect("simulation runs");
    Recorded {
        function,
        resources: result.resources,
        auth: result.auth,
        value: result.invoke_result.expect("simulated call succeeds"),
    }
}

fn encode(value: &impl WriteXdr) -> Vec<u8> {
    value.to_xdr(Limits::none()).expect("value encodes")
}

fn enforce(world: &World, recorded: &Recorded) -> Result<ScVal, String> {
    let snapshot = world.env.to_ledger_snapshot();
    let find = |key: &LedgerKey| -> (Option<Vec<u8>>, Option<TtlLedgerEntryMeta>) {
        let found: Option<(&LedgerEntry, Option<u32>)> = snapshot
            .entries()
            .into_iter()
            .find(|(known, _)| known.as_ref() == key)
            .map(|(_, (entry, lifetime))| (entry.as_ref(), *lifetime));
        match found {
            Some((entry, lifetime)) => {
                let bytes = encode(entry);
                let entry_size_for_rent = bytes.len() as u32;
                let lifetime = lifetime.map(|live_until_ledger| TtlLedgerEntryMeta {
                    live_until_ledger,
                    entry_size_for_rent,
                });
                (Some(bytes), lifetime)
            }
            None => (None, None),
        }
    };
    let footprint = &recorded.resources.footprint;
    let entries: Vec<_> = footprint
        .read_only
        .iter()
        .chain(footprint.read_write.iter())
        .map(find)
        .collect();
    let result = invoke_host_function(
        &Budget::default(),
        false,
        encode(&recorded.function),
        encode(&recorded.resources),
        &[],
        encode(&source()),
        recorded.auth.iter().map(encode).collect::<Vec<_>>().into_iter(),
        world.env.ledger().get(),
        entries.into_iter(),
        PRNG_SEED.to_vec(),
        &mut Vec::new(),
        None,
        None,
    )
    .map_err(|error| format!("{error:?}"))?;
    let bytes = result
        .encoded_invoke_result
        .map_err(|error| format!("{:?}", error.error))?;
    Ok(ScVal::from_xdr(bytes, Limits::none()).expect("result decodes"))
}

fn simulated_swap(world: &World) -> (Recorded, u64) {
    let action = Action::Swap(world.order(&world.adapter, ASSET_A, ASSET_B, MINIMUM));
    simulate(world, WITHDRAWAL, ASSET_A, &action)
}

fn simulate(world: &World, withdrawal: u64, asset: u32, action: &Action) -> (Recorded, u64) {
    let env = &world.env;
    let mut spend = world.unsigned(withdrawal, asset, 0);
    spend.relayer = Address::from_str(env, SOURCE_TEXT);
    world.prove(&mut spend, action);
    let arguments = match action {
        Action::Transfer(envelopes) => (&spend, envelopes).into_val(env),
        Action::Withdraw(recipient) => (&spend, recipient).into_val(env),
        Action::Swap(order) => (&spend, order).into_val(env),
    };
    let recorded = record(world, call(env, &world.pool, action.function(), arguments));
    let value = number(&recorded.value);
    (recorded, value)
}

fn number(value: &ScVal) -> u64 {
    match value {
        ScVal::U64(value) => *value,
        ScVal::U32(value) => u64::from(*value),
        other => panic!("unexpected result {other:?}"),
    }
}

pub fn stale_simulations(artifacts: &Artifacts) {
    let world = World::new(artifacts);
    world.fund(ASSET_A, FUNDS);
    world.advance(1);
    let router = HostileClient::new(&world.env, &world.router);
    let quoted = 2 * WITHDRAWAL;

    let (recorded, got) = simulated_swap(&world);
    assert_eq!(got, quoted);
    assert_eq!(enforce(&world, &recorded).as_ref().map(number), Ok(quoted));
    for price_move in [PRICE_MOVE, -PRICE_MOVE] {
        router.configure_router(&world.pair, &price_move);
        let result = enforce(&world, &recorded);
        let expected = (i128::from(quoted) - price_move) as u64;
        assert_eq!(result.as_ref().map(number), Ok(expected));
        println!("accept swap with the footprint recorded before the price moved: simulated {quoted}, got {expected}");
    }
    router.configure_router(&world.pair, &ADVERSE_MOVE);
    let error = enforce(&world, &recorded).expect_err("price is below the minimum");
    assert!(error.contains("Contract"), "{error}");
    println!("reject swap after the price fell below the minimum: {error}");
    router.configure_router(&world.pair, &0);

    let transfer = simulate(&world, 0, 0, &world.transfer_action()).0;
    let withdraw = simulate(&world, WITHDRAWAL, ASSET_A, &world.withdraw_action()).0;
    for _ in 0..5 {
        world.advance(1);
        world.fund(ASSET_A, FUNDS);
    }
    router.configure_router(&world.pair, &PRICE_MOVE);
    for (name, recorded) in [("transfer", &transfer), ("withdraw", &withdraw), ("swap", &recorded)] {
        let result = enforce(&world, recorded);
        assert!(result.is_ok(), "{name}: {result:?}");
        println!("accept {name} with a footprint recorded five insertions and ledgers earlier");
    }
    while world.client().next_index() < 64 {
        world.fund(ASSET_A, FUNDS);
    }
    world.advance(1);
    assert!(enforce(&world, &transfer).is_err());
    let renewed = record(&world, transfer.function.clone());
    assert!(enforce(&world, &renewed).is_ok());
    println!("reject transfer across a leaf chunk boundary, accept the same proof after a new simulation");
}

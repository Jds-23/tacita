use std::time::{Duration, Instant};

use fixture::Fixture;
use p3_koala_bear::KoalaBear;
use p3_matrix::dense::RowMajorMatrix;
use p3_uni_stark::{QuotientAir, prove};
use proof_system::config::{Config, Parameters, StarkProof, build};
use proof_system::wire::{Shape, write_elements};
use rand::rngs::{StdRng, SysRng};
use rand::{SeedableRng, TryRng};
use soroban_sdk::testutils::cost_estimate::NetworkInvocationResourceLimits;
use soroban_sdk::{Bytes, Env, Error, IntoVal, InvokeError, Symbol, Val, Vec as HostVec};
use statement::schedule::LOG_TRACE_ROWS;
use statement::witness::generate_unchecked;

pub const QUOTIENT_CHUNKS: usize = 8;
const SEED_BYTES: usize = 32;

pub struct Case {
    pub trace: RowMajorMatrix<KoalaBear>,
    pub public: Vec<KoalaBear>,
}

pub struct Execution {
    pub outcome: Result<(), Error>,
    pub cpu_instructions: i64,
    pub memory_bytes: i64,
}

fn fresh_randomness() -> StdRng {
    let mut seed = [0u8; SEED_BYTES];
    SysRng
        .try_fill_bytes(&mut seed)
        .expect("operating system randomness is available");
    StdRng::from_seed(seed)
}

pub fn fresh_config(parameters: &Parameters) -> Config {
    build(parameters, [fresh_randomness(), fresh_randomness()])
}

pub fn shape(parameters: Parameters, trace_columns: usize) -> Shape {
    Shape {
        parameters,
        trace_columns,
        quotient_chunks: QUOTIENT_CHUNKS,
        log_trace_rows: LOG_TRACE_ROWS,
    }
}

pub fn case(fixture: &Fixture) -> Case {
    let (trace, statement) = generate_unchecked(
        &fixture.witness,
        fixture.root,
        fixture.deposit,
        fixture.withdrawal,
        fixture.binding,
    );
    Case {
        trace,
        public: statement.to_elements(),
    }
}

pub fn prove_case<A: QuotientAir<Config>>(parameters: &Parameters, air: &A, case: &Case) -> (StarkProof, Duration) {
    let config = fresh_config(parameters);
    let started = Instant::now();
    let proof = prove(&config, air, case.trace.clone(), &case.public).expect("hiding budget holds");
    (proof, started.elapsed())
}

pub fn public_bytes(public: &[KoalaBear]) -> Vec<u8> {
    let mut bytes = Vec::new();
    write_elements(&mut bytes, public);
    bytes
}

pub struct Deployment {
    wasm: Vec<u8>,
    is_limited: bool,
}

impl Deployment {
    pub fn new(path: &str, is_limited: bool) -> Self {
        let wasm = std::fs::read(path).expect("verifier WASM is readable");
        Self { wasm, is_limited }
    }

    pub fn wasm_bytes(&self) -> usize {
        self.wasm.len()
    }

    pub fn hash_chain(&self, compressions: u32) -> i64 {
        let environment = Env::default();
        environment.cost_estimate().disable_resource_limits();
        let address = environment.register(self.wasm.as_slice(), ());
        let arguments: HostVec<Val> = (compressions,).into_val(&environment);
        environment.invoke_contract::<u32>(&address, &Symbol::new(&environment, "hash_chain"), arguments);
        environment.cost_estimate().resources().instructions
    }

    pub fn execute(&self, function: &str, prefix: &[u32], public: &[u8], proof: &[u8]) -> Execution {
        let environment = Env::default();
        if self.is_limited {
            let limits = soroban_sdk::testutils::cost_estimate::InvocationResourceLimits::mainnet();
            environment.cost_estimate().enforce_resource_limits(limits);
        } else {
            environment.cost_estimate().disable_resource_limits();
        }
        let address = environment.register(self.wasm.as_slice(), ());
        let mut arguments: HostVec<Val> = HostVec::new(&environment);
        for value in prefix {
            arguments.push_back((*value).into_val(&environment));
        }
        arguments.push_back(Bytes::from_slice(&environment, public).into_val(&environment));
        arguments.push_back(Bytes::from_slice(&environment, proof).into_val(&environment));
        let function = Symbol::new(&environment, function);
        let result = environment.try_invoke_contract::<(), Error>(&address, &function, arguments);
        let outcome = match result {
            Ok(Ok(())) => Ok(()),
            Ok(Err(error)) => panic!("unexpected return conversion {error:?}"),
            Err(Ok(error)) => Err(error),
            Err(Err(InvokeError::Contract(code))) => Err(Error::from_contract_error(code)),
            Err(Err(InvokeError::Abort)) => panic!("contract trapped"),
        };
        let resources = environment.cost_estimate().resources();
        Execution {
            outcome,
            cpu_instructions: resources.instructions,
            memory_bytes: resources.mem_bytes,
        }
    }
}

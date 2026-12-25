use fixture::Fixture;
use p3_koala_bear::KoalaBear;
use p3_matrix::dense::RowMajorMatrix;
use proof_system::wire::write_elements;
use soroban_sdk::testutils::cost_estimate::{InvocationResourceLimits, NetworkInvocationResourceLimits};
use soroban_sdk::{Bytes, Env, Error, IntoVal, InvokeError, Symbol, Val, Vec as HostVec};
use statement::witness::generate_unchecked;

pub struct Case {
    pub trace: RowMajorMatrix<KoalaBear>,
    pub public: Vec<KoalaBear>,
}

pub struct Execution {
    pub outcome: Result<(), Error>,
    pub cpu_instructions: i64,
    pub memory_bytes: i64,
}

pub fn case(fixture: &Fixture) -> Case {
    let (trace, statement) = generate_unchecked(&fixture.witness, fixture.deposit);
    Case {
        trace,
        public: statement.to_elements(),
    }
}

pub fn public_bytes(public: &[KoalaBear]) -> Vec<u8> {
    let mut bytes = Vec::new();
    write_elements(&mut bytes, public);
    bytes
}

pub struct Deployment {
    wasm: Vec<u8>,
}

impl Deployment {
    pub fn new(path: &str) -> Self {
        let wasm = std::fs::read(path).expect("verifier WASM is readable");
        Self { wasm }
    }

    pub fn wasm_bytes(&self) -> usize {
        self.wasm.len()
    }

    pub fn execute(&self, public: &[u8], proof: &[u8]) -> Execution {
        let environment = Env::default();
        let limits = InvocationResourceLimits::mainnet();
        environment.cost_estimate().enforce_resource_limits(limits);
        let address = environment.register(self.wasm.as_slice(), ());
        let mut arguments: HostVec<Val> = HostVec::new(&environment);
        arguments.push_back(Bytes::from_slice(&environment, public).into_val(&environment));
        arguments.push_back(Bytes::from_slice(&environment, proof).into_val(&environment));
        let function = Symbol::new(&environment, "verify");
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

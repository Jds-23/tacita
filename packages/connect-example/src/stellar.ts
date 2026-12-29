import {
  Account,
  Address,
  Asset,
  BASE_FEE,
  Keypair,
  Networks,
  Operation,
  StrKey,
  type Transaction,
  TransactionBuilder,
  authorizeEntry,
  nativeToScVal,
  rpc,
  type xdr,
} from "@stellar/stellar-sdk";

const RPC_URL = "https://soroban-testnet.stellar.org";
const EXPLORER_URL = "https://stellar.expert/explorer/testnet/tx/";
const TIMEOUT_SECONDS = 180;
const AUTH_VALID_LEDGERS = 100;
const POLL_ATTEMPTS = 30;
const POLL_DELAY_MS = 1000;
const SIGNATURE_BYTES = 64;
const STROOP_DECIMALS = 7;

export const NETWORK_PASSPHRASE = Networks.TESTNET;

const server = new rpc.Server(RPC_URL);
let sponsorKey: Promise<Keypair> | undefined;

export interface Payment {
  readonly from: string;
  readonly to: string;
  readonly amount: string;
}

export type SignTransaction = (transactionXdr: string) => Promise<string>;
export type SignAuthEntry = (preimageXdr: string) => Promise<string>;

export const explorerUrl = (hash: string) => `${EXPLORER_URL}${hash}`;

function stroops(amount: string): bigint {
  const parts = /^(\d{1,12})(?:\.(\d{1,7}))?$/.exec(amount);
  if (!parts) throw new Error("Enter an amount such as 1 or 0.5, with at most 7 decimals.");
  const value = BigInt(`${parts[1]}${(parts[2] ?? "").padEnd(STROOP_DECIMALS, "0")}`);
  if (value === 0n) throw new Error("The amount must be more than zero.");
  return value;
}

function check({ to, amount }: Payment): bigint {
  if (!StrKey.isValidEd25519PublicKey(to)) throw new Error("Enter a destination address that starts with G.");
  return stroops(amount);
}

async function submit(transaction: Transaction): Promise<string> {
  const sent = await server.sendTransaction(transaction);
  if (sent.status !== "PENDING") {
    const reason = sent.errorResult?.result.type ?? sent.status;
    throw new Error(`Stellar did not accept the transaction: ${reason}`);
  }
  const result = await server.pollTransaction(sent.hash, { attempts: POLL_ATTEMPTS, sleepStrategy: () => POLL_DELAY_MS });
  if (result.status !== rpc.Api.GetTransactionStatus.SUCCESS) {
    throw new Error(`Transaction ${sent.hash} ended with status ${result.status}.`);
  }
  return sent.hash;
}

export async function sendPayment(payment: Payment, sign: SignTransaction): Promise<string> {
  check(payment);
  const source = await server.getAccount(payment.from);
  const transaction = new TransactionBuilder(source, { fee: BASE_FEE, networkPassphrase: NETWORK_PASSPHRASE })
    .addOperation(Operation.payment({ destination: payment.to, asset: Asset.native(), amount: payment.amount }))
    .setTimeout(TIMEOUT_SECONDS)
    .build();
  const signed = await sign(transaction.toXDR());
  return submit(TransactionBuilder.fromXDR(signed, NETWORK_PASSPHRASE) as Transaction);
}

async function fundedSponsor(): Promise<Keypair> {
  const key = Keypair.random();
  await server.fundAddress(key.publicKey());
  return key;
}

function sponsor(): Promise<Keypair> {
  sponsorKey ??= fundedSponsor().catch((error: unknown) => {
    sponsorKey = undefined;
    throw error;
  });
  return sponsorKey;
}

async function simulate(transaction: Transaction, mode: rpc.Api.SimulationAuthMode) {
  const simulation = await server.simulateTransaction(transaction, undefined, mode);
  if (!rpc.Api.isSimulationSuccess(simulation)) throw new Error(`Simulation failed: ${simulation.error}`);
  return simulation;
}

function signature(base64: string): Uint8Array {
  const bytes = Uint8Array.from(atob(base64), (character) => character.charCodeAt(0));
  if (bytes.length !== SIGNATURE_BYTES) throw new Error("The wallet returned a signature of the wrong length.");
  return bytes;
}

export async function sendSponsored(payment: Payment, sign: SignAuthEntry): Promise<{ hash: string; sponsor: string }> {
  const value = check(payment);
  const key = await sponsor();
  const sequence = (await server.getAccount(key.publicKey())).sequenceNumber();
  const build = (auth: xdr.SorobanAuthorizationEntry[]) =>
    new TransactionBuilder(new Account(key.publicKey(), sequence), { fee: BASE_FEE, networkPassphrase: NETWORK_PASSPHRASE })
      .addOperation(
        Operation.invokeContractFunction({
          contract: Asset.native().contractId(NETWORK_PASSPHRASE),
          function: "transfer",
          args: [new Address(payment.from).toScVal(), new Address(payment.to).toScVal(), nativeToScVal(value, { type: "i128" })],
          auth,
        }),
      )
      .setTimeout(TIMEOUT_SECONDS)
      .build();

  const recorded = await simulate(build([]), "record");
  const validUntil = recorded.latestLedger + AUTH_VALID_LEDGERS;
  const entries: xdr.SorobanAuthorizationEntry[] = [];
  for (const entry of recorded.result?.auth ?? []) {
    entries.push(
      await authorizeEntry(
        entry,
        async (preimage) => ({ signature: signature(await sign(preimage.toXdr("base64"))), publicKey: payment.from }),
        validUntil,
        NETWORK_PASSPHRASE,
      ),
    );
  }
  if (entries.length !== 1 || entries[0]?.credentials.type === "sorobanCredentialsSourceAccount") {
    throw new Error("Simulation did not ask the connected account to authorize the transfer.");
  }

  const signed = build(entries);
  const transaction = rpc.assembleTransaction(signed, await simulate(signed, "enforce")).build();
  transaction.sign(key);
  return { hash: await submit(transaction), sponsor: key.publicKey() };
}

import { Keypair, TransactionBuilder, encodeMuxedAccountToAddress, xdr } from "@stellar/stellar-sdk";
import { paymentToPool, poolDeposit } from "../chain/deposit";
import { network } from "../config";
import type { Accounts, DepositCall } from "../wasm/client_wasm.js";

const MAXIMUM_FEE = 20_000_000;
const LONGEST_VALIDITY_SECONDS = 300;
const MILLISECONDS = 1_000;

function invoked({ body }: xdr.Operation): xdr.InvokeContractArgs {
  if (body.type === "invokeHostFunction" && body.invokeHostFunctionOp.hostFunction.type === "hostFunctionTypeInvokeContract") {
    return body.invokeHostFunctionOp.hostFunction.invokeContract;
  }
  throw new Error("the operation does not call a contract");
}

const authorized = (operation: xdr.Operation, subInvocations: xdr.SorobanAuthorizedInvocation[]): xdr.SorobanAuthorizedInvocation =>
  new xdr.SorobanAuthorizedInvocation({
    function: xdr.SorobanAuthorizedFunction.sorobanAuthorizedFunctionTypeContractFn(invoked(operation)),
    subInvocations,
  });

function isPlannedDeposit(envelope: xdr.TransactionEnvelope, owner: string, call: DepositCall): boolean {
  if (envelope.type !== "envelopeTypeTx") return false;
  const { sourceAccount, fee, memo, operations } = envelope.v1.tx;
  const [operation] = operations;
  if (!operation || operations.length !== 1 || operation.sourceAccount !== null || operation.body.type !== "invokeHostFunction") return false;
  if (encodeMuxedAccountToAddress(sourceAccount) !== owner || memo.type !== "memoNone" || fee > MAXIMUM_FEE) return false;
  const { hostFunction, auth } = operation.body.invokeHostFunctionOp;
  const deposit = poolDeposit(owner, call);
  const allowed = authorized(deposit, [authorized(paymentToPool(owner, call), [])]);
  return (
    hostFunction.type === "hostFunctionTypeInvokeContract" &&
    hostFunction.invokeContract.equals(invoked(deposit)) &&
    auth.length <= 1 &&
    auth.every(({ credentials, rootInvocation }) => credentials.type === "sorobanCredentialsSourceAccount" && rootInvocation.equals(allowed))
  );
}

function expiresSoon(validUntil: number): boolean {
  return validUntil > 0 && validUntil <= Date.now() / MILLISECONDS + LONGEST_VALIDITY_SECONDS;
}

export class PublicAccount {
  readonly #keypair: Keypair;

  constructor(root: Accounts) {
    this.#keypair = Keypair.fromRawEd25519Seed(root.publicSecret());
  }

  get address(): string {
    return this.#keypair.publicKey();
  }

  secret(): string {
    return this.#keypair.secret();
  }

  signDeposit(envelope: string, call: DepositCall): string {
    if (!isPlannedDeposit(xdr.TransactionEnvelope.fromXdr(envelope, "base64"), this.address, call)) {
      throw new Error("the transaction is not the deposit you reviewed, nothing was signed");
    }
    const transaction = TransactionBuilder.fromXDR(envelope, network.passphrase);
    if (!("timeBounds" in transaction) || !expiresSoon(Number(transaction.timeBounds?.maxTime ?? 0))) {
      throw new Error("the deposit stays valid for too long, nothing was signed");
    }
    transaction.sign(this.#keypair);
    return transaction.toXDR();
  }
}

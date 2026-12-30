import { FeeBumpTransaction, StrKey, TransactionBuilder, hash, inspectAuthEntry, scValToBigInt, xdr } from "@stellar/stellar-sdk";
import type { SignRequest } from "../../../connect/src/protocol";
import { formatUnits } from "../amount";
import { toHex } from "../chain/events";
import { assets, blendPools, network } from "../config";
import type { AuthorizationPreimage } from "../wallet/signing";
import type { ContractCall, Detail, Review, Step } from "./api";
import { type BlendReading, readBlend } from "./blend";
import { InvalidRequest } from "./channel";
import {
  accountId,
  amount,
  asset,
  assetCode,
  balanceId,
  baseAccount,
  data,
  duration,
  executable,
  flags,
  hex,
  ledgerKey,
  moment,
  muxed,
  named,
  plainAddress,
  predicate,
  price,
  quoted,
  scValue,
  signerKey,
  text,
  units,
  wasmSummary,
} from "./values";

const MAXIMUM_XDR_LENGTH = 200_000;
const MAXIMUM_SIGNATURES = 20;
const MAXIMUM_CALL_DEPTH = 16;
const USUAL_VALIDITY_SECONDS = 3_600;
const MILLISECONDS = 1_000;
const TRANSFER = "transfer";
const GIVEN_HERE = "given by this signature";
const NEW_CONTRACT = "New contract";
const CREATE_NAME = "create contract";

const ACCOUNT_FLAGS: ReadonlyMap<number, string> = new Map([
  [1, "holders need approval"],
  [2, "approval can be revoked"],
  [4, "flags are locked forever"],
  [8, "clawback is enabled"],
]);
const TRUSTLINE_FLAGS: ReadonlyMap<number, string> = new Map([
  [1, "authorized"],
  [2, "may only keep existing offers"],
  [4, "clawback is enabled"],
]);

interface TokenCall {
  readonly owner: number;
  readonly amount: number;
}

const TOKEN_MOVES: ReadonlyMap<string, TokenCall> = new Map([
  [TRANSFER, { owner: 0, amount: 2 }],
  ["transfer_from", { owner: 1, amount: 3 }],
  ["burn", { owner: 0, amount: 1 }],
  ["burn_from", { owner: 1, amount: 2 }],
]);
const APPROVE = "approve";
const TOKEN_CALLS: ReadonlyMap<string, TokenCall> = new Map([...TOKEN_MOVES, [APPROVE, { owner: 0, amount: 2 }]]);
const ADMIN_CALLS: ReadonlySet<string> = new Set(["clawback", "set_admin", "set_authorized"]);

const Danger = {
  control: "This can give control of the account to someone else, or lock you out of it.",
  settings: "This changes the settings of the account.",
  merge: "This closes the account and sends all its XLM to the destination.",
  trust: "This changes who may hold or use an asset.",
  sponsorship: "This changes who pays the reserves of ledger entries.",
  clawback: "This takes an asset away from its holder.",
  sequence: "This can make every later transaction of the account impossible.",
  code: "This puts new contract code on the network.",
  approval: "This lets another address spend tokens later without asking again.",
  nestedMove: "A call inside this request moves tokens out of the account.",
  admin: "This uses the admin rights of a token.",
  unknown: "This app could not fully read this operation.",
} as const;

export type Decoded =
  | { readonly kind: "transaction"; readonly review: Review; readonly envelope: string }
  | { readonly kind: "authEntry"; readonly review: Review; readonly preimage: AuthorizationPreimage };

interface CallScope {
  readonly account: string;
  readonly dangers: Set<string>;
}

interface Body {
  readonly title: string;
  readonly plain?: readonly string[] | undefined;
  readonly details: readonly Detail[];
  readonly calls?: readonly ContractCall[];
  readonly danger?: string | undefined;
}

interface Content {
  readonly source: string;
  readonly sourceAccount: string;
  readonly fee: number;
  readonly sequence: bigint;
  readonly timeBounds: xdr.TimeBounds | null;
  readonly conditions: xdr.PreconditionsV2 | undefined;
  readonly memo: xdr.Memo;
  readonly operations: readonly xdr.Operation[];
  readonly soroban: xdr.SorobanTransactionData | undefined;
  readonly signatures: number;
}

type AuthorizedCall = Pick<ContractCall, "contract" | "name" | "plain" | "arguments" | "asks">;

const detail = (label: string, value: string | number | bigint): Detail => ({ label, value: String(value) });

const notable = (label: string, value: string | number | bigint): Detail => ({ ...detail(label, value), isNotable: true });

const optional = <Value>(label: string, value: Value | null, show: (value: Value) => string | number): Detail[] =>
  value === null ? [] : [detail(label, show(value))];

const numbered = (label: string, values: readonly string[]): Detail[] =>
  values.map((value, index) => detail(values.length === 1 ? label : `${label} ${index + 1}`, value));

const warnings = (dangers: ReadonlySet<string>): string | undefined => (dangers.size > 0 ? [...dangers].join(" ") : undefined);

const isAddress = (value: xdr.ScVal | undefined, address: string): boolean =>
  value?.type === "scvAddress" && plainAddress(value.address) === address;

function argumentsOf({ contractAddress, functionName, args }: xdr.InvokeContractArgs): string[] {
  const contract = plainAddress(contractAddress);
  const token = assets.find((listed) => listed.contract === contract);
  const position = token && TOKEN_CALLS.get(functionName.toString())?.amount;
  return args.map((value, index) => {
    const shown = scValue(value);
    if (!token || index !== position || value.type !== "scvI128") return shown;
    const quantity = scValToBigInt(value);
    return quantity < 0n ? shown : `${shown} (${formatUnits(quantity, token)} ${token.code})`;
  });
}

function plainCall({ contractAddress, functionName, args }: xdr.InvokeContractArgs, blend: BlendReading | undefined, account: string): string | undefined {
  const contract = plainAddress(contractAddress);
  if (blend) return blend.isClear ? `${blend.asks.join("; ")} on ${blendPools.get(contract) ?? contract}` : undefined;
  const token = assets.find((listed) => listed.contract === contract);
  const [from, to, quantity, ...rest] = args;
  if (!token || functionName.toString() !== TRANSFER || rest.length > 0 || !isAddress(from, account)) return undefined;
  if (to?.type !== "scvAddress" || quantity?.type !== "scvI128") return undefined;
  const moved = scValToBigInt(quantity);
  return moved < 0n ? undefined : `Send ${formatUnits(moved, token)} ${token.code} to ${named(plainAddress(to.address))}`;
}

function plainTree({ plain, calls }: Pick<ContractCall, "plain" | "calls">): readonly string[] | undefined {
  if (plain === undefined) return undefined;
  const lines = [plain];
  for (const call of calls) {
    const inner = plainTree(call);
    if (!inner) return undefined;
    lines.push(...inner);
  }
  return lines;
}

function describeInvocation(call: xdr.InvokeContractArgs, scope: CallScope, isNested: boolean): AuthorizedCall {
  const name = call.functionName.toString();
  const move = TOKEN_MOVES.get(name);
  if (isNested && move && isAddress(call.args[move.owner], scope.account)) scope.dangers.add(Danger.nestedMove);
  if (name === APPROVE) scope.dangers.add(Danger.approval);
  if (ADMIN_CALLS.has(name)) scope.dangers.add(Danger.admin);
  const blend = readBlend(call, scope.account);
  for (const risk of blend?.risks ?? []) scope.dangers.add(risk);
  return { contract: named(plainAddress(call.contractAddress)), name: text(call.functionName), plain: plainCall(call, blend, scope.account), arguments: argumentsOf(call), asks: blend?.asks ?? [] };
}

function describeCreation(
  { contractIdPreimage: origin, executable: code }: xdr.CreateContractArgs | xdr.CreateContractArgsV2,
  constructorArgs: readonly xdr.ScVal[],
  scope: CallScope,
): AuthorizedCall {
  scope.dangers.add(Danger.code);
  const from =
    origin.type === "contractIdPreimageFromAddress"
      ? [`deployer ${named(plainAddress(origin.fromAddress.address))}`, `salt ${hex(origin.fromAddress.salt.toBytes())}`]
      : [`token of ${asset(origin.fromAsset)}`];
  return {
    contract: NEW_CONTRACT,
    name: CREATE_NAME,
    plain: undefined,
    asks: [],
    arguments: [executable(code), ...from, ...constructorArgs.map((value) => `constructor argument ${scValue(value)}`)],
  };
}

function describeFunction(called: xdr.SorobanAuthorizedFunction, scope: CallScope, isNested: boolean): AuthorizedCall {
  switch (called.type) {
    case "sorobanAuthorizedFunctionTypeContractFn":
      return describeInvocation(called.contractFn, scope, isNested);
    case "sorobanAuthorizedFunctionTypeCreateContractHostFn":
      return describeCreation(called.createContractHostFn, [], scope);
    case "sorobanAuthorizedFunctionTypeCreateContractV2HostFn":
      return describeCreation(called.createContractV2HostFn, called.createContractV2HostFn.constructorArgs, scope);
  }
}

function describeTree(tree: xdr.SorobanAuthorizedInvocation, scope: CallScope, isNested: boolean, depth = 0): ContractCall {
  if (depth >= MAXIMUM_CALL_DEPTH) throw new InvalidRequest("The contract calls in this request are nested too deeply.");
  return {
    ...describeFunction(tree.function, scope, isNested),
    calls: tree.subInvocations.map((inner) => describeTree(inner, scope, true, depth + 1)),
  };
}

const callDetails = (call: AuthorizedCall): Detail[] => [
  ...numbered("Asks Blend to", call.asks),
  detail("Contract", call.contract),
  detail("Function", call.name),
  ...(call.arguments.length === 0 ? [detail("Arguments", "none")] : call.arguments.map((value, index) => detail(`Argument ${index + 1}`, value))),
];

function describeAuthorization(entry: xdr.SorobanAuthorizationEntry, source: string, account: string): string {
  const info = inspectAuthEntry(entry);
  if (info.credentialType === "sourceAccount") {
    return source === account ? GIVEN_HERE : `given by the signature of ${source}`;
  }
  const signers = info.signers.map(({ address, signed }) => `${named(address)} (${signed ? "signed" : "not signed"})`);
  return `given separately by ${signers.join(", ")}, nonce ${info.nonce}, until ledger ${info.signatureExpirationLedger}`;
}

function isWholeCall(host: xdr.HostFunction, tree: xdr.SorobanAuthorizedInvocation): boolean {
  return (
    host.type === "hostFunctionTypeInvokeContract" &&
    tree.function.type === "sorobanAuthorizedFunctionTypeContractFn" &&
    host.invokeContract.equals(tree.function.contractFn)
  );
}

function describeHost(host: xdr.HostFunction, scope: CallScope): Omit<Body, "plain"> & { readonly plain?: string | undefined } {
  switch (host.type) {
    case "hostFunctionTypeInvokeContract": {
      const call = describeInvocation(host.invokeContract, scope, false);
      return { title: `Call ${call.name}`, plain: call.plain, details: callDetails(call) };
    }
    case "hostFunctionTypeCreateContract":
      return { title: "Create a contract", details: callDetails(describeCreation(host.createContract, [], scope)) };
    case "hostFunctionTypeCreateContractV2":
      return {
        title: "Create a contract",
        details: callDetails(describeCreation(host.createContractV2, host.createContractV2.constructorArgs, scope)),
      };
    case "hostFunctionTypeUploadContractWasm":
      scope.dangers.add(Danger.code);
      return { title: "Upload contract code", details: [detail("Code", wasmSummary(host.wasm))] };
  }
}

function describeHostFunction({ hostFunction, auth }: xdr.InvokeHostFunctionOp, source: string, account: string): Body {
  const scope: CallScope = { account, dangers: new Set() };
  const { title, plain, details } = describeHost(hostFunction, scope);
  const wholeCall = auth.findIndex(({ rootInvocation }) => isWholeCall(hostFunction, rootInvocation));
  const trees = auth.map(({ rootInvocation }, index) => describeTree(rootInvocation, scope, index !== wholeCall));
  const calls = trees.flatMap((tree, index) => (index === wholeCall ? tree.calls : [tree]));
  const givers = auth.map((entry) => describeAuthorization(entry, source, account));
  const isWhole = trees.every((_, index) => index === wholeCall) && givers.every((giver) => giver === GIVEN_HERE);
  return {
    title,
    plain: isWhole ? plainTree({ plain, calls }) : undefined,
    details: [...details, ...givers.map((giver, index) => detail(`Authorization ${index + 1}`, giver))],
    calls,
    danger: warnings(scope.dangers),
  };
}

function describeOptions(options: xdr.SetOptionsOp): Body {
  const { masterWeight, lowThreshold, medThreshold, highThreshold, signer } = options;
  const givesControl = [masterWeight, lowThreshold, medThreshold, highThreshold, signer].some((value) => value !== null);
  return {
    title: "Change account settings",
    details: [
      ...optional("Inflation destination", options.inflationDest, accountId),
      ...optional("Flags to clear", options.clearFlags, (bits) => flags(bits, ACCOUNT_FLAGS)),
      ...optional("Flags to set", options.setFlags, (bits) => flags(bits, ACCOUNT_FLAGS)),
      ...optional("Weight of the account key", masterWeight, String),
      ...optional("Low threshold", lowThreshold, String),
      ...optional("Medium threshold", medThreshold, String),
      ...optional("High threshold", highThreshold, String),
      ...optional("Home domain", options.homeDomain, (domain) => (domain.length === 0 ? "removed" : quoted(domain))),
      ...optional("Signer", signer, ({ key, weight }) => `${signerKey(key)} with weight ${weight}${weight === 0 ? " (removed)" : ""}`),
    ],
    danger: givesControl ? Danger.control : Danger.settings,
  };
}

const offerId = (id: bigint): string => (id === 0n ? "0 (a new offer)" : String(id));
const offerAmount = (value: bigint, of: xdr.Asset): string => `${amount(value, of)}${value === 0n ? " (removes the offer)" : ""}`;

function describeOperation(
  body: xdr.OperationBody,
  source: string,
  account: string,
  soroban: xdr.SorobanTransactionData | undefined,
): Body {
  switch (body.type) {
    case "createAccount": {
      const { destination, startingBalance } = body.createAccountOp;
      return {
        title: "Create an account",
        plain: [`Create the account ${accountId(destination)} with ${units(startingBalance)} XLM`],
        details: [detail("New account", accountId(destination)), detail("Starting balance", `${units(startingBalance)} XLM (native)`)],
      };
    }
    case "payment": {
      const { destination, asset: paid, amount: quantity } = body.paymentOp;
      return { title: "Send a payment", plain: [`Send ${amount(quantity, paid)} to ${muxed(destination)}`], details: [detail("Amount", amount(quantity, paid)), detail("Destination", muxed(destination))] };
    }
    case "pathPaymentStrictReceive": {
      const { sendAsset, sendMax, destination, destAsset, destAmount, path } = body.pathPaymentStrictReceiveOp;
      return {
        title: "Convert and send a payment",
        plain: [`Send at most ${amount(sendMax, sendAsset)}, so that ${muxed(destination)} receives ${amount(destAmount, destAsset)}`],
        details: [
          detail("Sends at most", amount(sendMax, sendAsset)),
          detail("Destination", muxed(destination)),
          detail("Destination receives", amount(destAmount, destAsset)),
          ...numbered("Converted through", path.map(asset)).map((hop) => ({ ...hop, isNotable: true })),
        ],
      };
    }
    case "pathPaymentStrictSend": {
      const { sendAsset, sendAmount, destination, destAsset, destMin, path } = body.pathPaymentStrictSendOp;
      return {
        title: "Convert and send a payment",
        plain: [`Send ${amount(sendAmount, sendAsset)}, so that ${muxed(destination)} receives at least ${amount(destMin, destAsset)}`],
        details: [
          detail("Sends", amount(sendAmount, sendAsset)),
          detail("Destination", muxed(destination)),
          detail("Destination receives at least", amount(destMin, destAsset)),
          ...numbered("Converted through", path.map(asset)).map((hop) => ({ ...hop, isNotable: true })),
        ],
      };
    }
    case "manageSellOffer": {
      const offer = body.manageSellOfferOp;
      return {
        title: "Offer to sell",
        details: [
          detail("Sells", offerAmount(offer.amount, offer.selling)),
          detail("Buys", asset(offer.buying)),
          detail("Price of what is sold, in what is bought", price(offer.price)),
          detail("Offer", offerId(offer.offerId)),
        ],
      };
    }
    case "manageBuyOffer": {
      const offer = body.manageBuyOfferOp;
      return {
        title: "Offer to buy",
        details: [
          detail("Buys", offerAmount(offer.buyAmount, offer.buying)),
          detail("Sells", asset(offer.selling)),
          detail("Price of what is bought, in what is sold", price(offer.price)),
          detail("Offer", offerId(offer.offerId)),
        ],
      };
    }
    case "createPassiveSellOffer": {
      const offer = body.createPassiveSellOfferOp;
      return {
        title: "Offer to sell passively",
        details: [
          detail("Sells", amount(offer.amount, offer.selling)),
          detail("Buys", asset(offer.buying)),
          detail("Price of what is sold, in what is bought", price(offer.price)),
        ],
      };
    }
    case "setOptions":
      return describeOptions(body.setOptionsOp);
    case "changeTrust": {
      const { line, limit } = body.changeTrustOp;
      return {
        title: limit === 0n ? "Remove a trustline" : "Trust an asset",
        details: [detail("Asset", asset(line)), detail("Limit", units(limit))],
      };
    }
    case "allowTrust": {
      const { trustor, asset: code, authorize } = body.allowTrustOp;
      const shown = assetCode(code.type === "assetTypeCreditAlphanum4" ? code.assetCode4 : code.assetCode12);
      return {
        title: "Change an asset permission",
        details: [
          detail("Holder", accountId(trustor)),
          detail("Asset", `${shown} issued by ${source}`),
          detail("Permission", flags(authorize, TRUSTLINE_FLAGS)),
        ],
        danger: Danger.trust,
      };
    }
    case "setTrustLineFlags": {
      const { trustor, asset: held, clearFlags, setFlags } = body.setTrustLineFlagsOp;
      return {
        title: "Change an asset permission",
        details: [
          detail("Holder", accountId(trustor)),
          detail("Asset", asset(held)),
          detail("Flags to clear", flags(clearFlags, TRUSTLINE_FLAGS)),
          detail("Flags to set", flags(setFlags, TRUSTLINE_FLAGS)),
        ],
        danger: Danger.trust,
      };
    }
    case "accountMerge":
      return { title: "Close the account", plain: [`Close the account and send all its XLM to ${muxed(body.destination)}`], details: [detail("Destination of all XLM", muxed(body.destination))], danger: Danger.merge };
    case "inflation":
      return { title: "Run inflation", details: [] };
    case "manageData": {
      const { dataName, dataValue } = body.manageDataOp;
      return {
        title: dataValue === null ? "Remove a data entry" : "Write a data entry",
        details: [detail("Name", quoted(dataName)), detail("Value", dataValue === null ? "removed" : data(dataValue.toBytes()))],
      };
    }
    case "bumpSequence":
      return {
        title: "Raise the sequence number",
        details: [detail("New sequence number", body.bumpSequenceOp.bumpTo)],
        danger: Danger.sequence,
      };
    case "createClaimableBalance": {
      const { asset: held, amount: quantity, claimants } = body.createClaimableBalanceOp;
      return {
        title: "Create a claimable balance",
        details: [
          detail("Amount", amount(quantity, held)),
          ...numbered("Can be claimed by", claimants.map(({ v0 }) => `${accountId(v0.destination)} ${predicate(v0.predicate)}`)),
        ],
      };
    }
    case "claimClaimableBalance":
      return { title: "Claim a balance", details: [detail("Balance", balanceId(body.claimClaimableBalanceOp.balanceId))] };
    case "beginSponsoringFutureReserves":
      return {
        title: "Start paying reserves for another account",
        details: [detail("Sponsored account", accountId(body.beginSponsoringFutureReservesOp.sponsoredId))],
        danger: Danger.sponsorship,
      };
    case "endSponsoringFutureReserves":
      return { title: "Stop having reserves paid by a sponsor", details: [], danger: Danger.sponsorship };
    case "revokeSponsorship": {
      const revoked = body.revokeSponsorshipOp;
      return {
        title: "Revoke a sponsorship",
        details:
          revoked.type === "revokeSponsorshipLedgerEntry"
            ? [detail("Ledger entry", ledgerKey(revoked.ledgerKey))]
            : [detail("Account", accountId(revoked.signer.accountId)), detail("Signer", signerKey(revoked.signer.signerKey))],
        danger: Danger.sponsorship,
      };
    }
    case "clawback": {
      const { asset: held, from, amount: quantity } = body.clawbackOp;
      return {
        title: "Claw back an asset",
        details: [detail("Amount", amount(quantity, held)), detail("Taken from", muxed(from))],
        danger: Danger.clawback,
      };
    }
    case "clawbackClaimableBalance":
      return {
        title: "Claw back a claimable balance",
        details: [detail("Balance", balanceId(body.clawbackClaimableBalanceOp.balanceId))],
        danger: Danger.clawback,
      };
    case "liquidityPoolDeposit": {
      const { liquidityPoolId, maxAmountA, maxAmountB, minPrice, maxPrice } = body.liquidityPoolDepositOp;
      return {
        title: "Deposit into a liquidity pool",
        details: [
          detail("Liquidity pool", toHex(liquidityPoolId.toBytes())),
          detail("Most of the first asset", units(maxAmountA)),
          detail("Most of the second asset", units(maxAmountB)),
          detail("Lowest price", price(minPrice)),
          detail("Highest price", price(maxPrice)),
        ],
      };
    }
    case "liquidityPoolWithdraw": {
      const { liquidityPoolId, amount: shares, minAmountA, minAmountB } = body.liquidityPoolWithdrawOp;
      return {
        title: "Withdraw from a liquidity pool",
        details: [
          detail("Liquidity pool", toHex(liquidityPoolId.toBytes())),
          detail("Pool shares", units(shares)),
          detail("Least of the first asset", units(minAmountA)),
          detail("Least of the second asset", units(minAmountB)),
        ],
      };
    }
    case "invokeHostFunction":
      return describeHostFunction(body.invokeHostFunctionOp, source, account);
    case "extendFootprintTtl":
      return {
        title: "Extend the lifetime of contract data",
        details: [
          detail("Extended to", `${body.extendFootprintTtlOp.extendTo} ledgers from now`),
          ...numbered("Entry", (soroban?.resources.footprint.readOnly ?? []).map(ledgerKey)),
        ],
      };
    case "restoreFootprint":
      return {
        title: "Restore archived contract data",
        details: numbered("Entry", (soroban?.resources.footprint.readWrite ?? []).map(ledgerKey)),
      };
    default:
      return { title: "Unknown operation", details: [detail("Raw operation", (body as xdr.OperationBody).toXdr("base64"))], danger: Danger.unknown };
  }
}

function describeMemo(memo: xdr.Memo): Detail {
  switch (memo.type) {
    case "memoNone":
      return detail("Memo", "none");
    case "memoText":
      return notable("Memo (text)", quoted(memo.text));
    case "memoId":
      return notable("Memo (number)", memo.id);
    case "memoHash":
      return notable("Memo (hash)", toHex(memo.hash.toBytes()));
    case "memoReturn":
      return notable("Memo (return hash)", toHex(memo.retHash.toBytes()));
  }
}

function describeTimes(bounds: xdr.TimeBounds | null): Detail[] {
  const now = BigInt(Math.floor(Date.now() / MILLISECONDS));
  const from = bounds?.minTime ?? 0n;
  const until = bounds?.maxTime ?? 0n;
  const isUsualEnd = until > now && until <= now + BigInt(USUAL_VALIDITY_SECONDS);
  return [
    { ...detail("Valid from", from > 0n ? moment(from) : "now"), isNotable: from > now },
    { ...detail("Valid until", until > 0n ? moment(until) : "no time limit"), isNotable: !isUsualEnd },
  ];
}

const describeConditions = ({ ledgerBounds, minSeqNum, minSeqAge, minSeqLedgerGap, extraSigners }: xdr.PreconditionsV2): Detail[] => [
  ...optional("Valid ledgers", ledgerBounds, ({ minLedger, maxLedger }) => `from ${minLedger} ${maxLedger === 0 ? "without an end" : `to before ${maxLedger}`}`),
  ...optional("Lowest current sequence number", minSeqNum, String),
  ...(minSeqAge === 0n ? [] : [detail("Sequence number unchanged for", duration(minSeqAge))]),
  ...(minSeqLedgerGap === 0 ? [] : [detail("Sequence number unchanged for", `${minSeqLedgerGap} ledgers`)]),
  ...numbered("Also needs the signer", extraSigners.map(signerKey)),
];

function describeResources({ resourceFee, resources, ext }: xdr.SorobanTransactionData): Detail[] {
  const { footprint, instructions, diskReadBytes, writeBytes } = resources;
  return [
    detail("Contract resource fee, part of the maximum fee", `${units(resourceFee)} XLM`),
    detail(
      "Contract resources",
      `${instructions} instructions, ${diskReadBytes} bytes read, ${writeBytes} bytes written, ${footprint.readOnly.length} ledger entries read, ${footprint.readWrite.length} written`,
    ),
    ...(ext.type === "resourceExt" ? [detail("Archived entries to restore", ext.resourceExt.archivedSorobanEntries.join(", ") || "none")] : []),
  ];
}

function contentOf(envelope: xdr.TransactionEnvelope): Content {
  switch (envelope.type) {
    case "envelopeTypeTxFeeBump":
      throw new InvalidRequest("Fee bump transactions are not supported.");
    case "envelopeTypeTxV0": {
      const { tx, signatures } = envelope.v0;
      const source = baseAccount(xdr.MuxedAccount.keyTypeEd25519(tx.sourceAccountEd25519));
      return {
        source,
        sourceAccount: source,
        fee: tx.fee,
        sequence: tx.seqNum,
        timeBounds: tx.timeBounds,
        conditions: undefined,
        memo: tx.memo,
        operations: tx.operations,
        soroban: undefined,
        signatures: signatures.length,
      };
    }
    case "envelopeTypeTx": {
      const { tx, signatures } = envelope.v1;
      const conditions = tx.cond.type === "precondV2" ? tx.cond.v2 : undefined;
      return {
        source: muxed(tx.sourceAccount),
        sourceAccount: baseAccount(tx.sourceAccount),
        fee: tx.fee,
        sequence: tx.seqNum,
        timeBounds: tx.cond.type === "precondTime" ? tx.cond.timeBounds : (conditions?.timeBounds ?? null),
        conditions,
        memo: tx.memo,
        operations: tx.operations,
        soroban: tx.ext.type === "sorobanData" ? tx.ext.sorobanData : undefined,
        signatures: signatures.length,
      };
    }
  }
}

function describeStep({ sourceAccount, body }: xdr.Operation, content: Content, account: string): Step {
  const shownSource = sourceAccount ? muxed(sourceAccount) : content.source;
  const source = sourceAccount ? baseAccount(sourceAccount) : content.sourceAccount;
  const { title, plain, details, calls, danger } = describeOperation(body, source, account, content.soroban);
  return {
    title,
    plain: shownSource === account ? plain : undefined,
    details: [...details, ...(shownSource === account ? [] : [detail("Acts for the account", shownSource)])],
    calls: calls ?? [],
    danger,
  };
}

function parse<Value extends xdr.TransactionEnvelope | xdr.HashIdPreimage>(
  type: { fromXdr(input: string, format: "base64"): Value },
  encoded: string,
  problem: string,
): Value {
  let value: Value;
  let canonical: string;
  try {
    value = type.fromXdr(encoded, "base64");
    canonical = value.toXdr("base64");
  } catch {
    throw new InvalidRequest(problem);
  }
  if (canonical !== encoded) throw new InvalidRequest(problem);
  return value;
}

function decodeTransaction(encoded: string, account: string): Decoded {
  const problem = "The transaction could not be read.";
  const content = contentOf(parse<xdr.TransactionEnvelope>(xdr.TransactionEnvelope, encoded, problem));
  if (TransactionBuilder.fromXDR(encoded, network.passphrase) instanceof FeeBumpTransaction) throw new InvalidRequest(problem);
  if (content.operations.length === 0) throw new InvalidRequest("The transaction has no operations.");
  if (content.signatures >= MAXIMUM_SIGNATURES) throw new InvalidRequest("The transaction has no room for another signature.");
  const isNeeded =
    content.sourceAccount === account ||
    content.operations.some(({ sourceAccount }) => sourceAccount !== null && baseAccount(sourceAccount) === account);
  if (!isNeeded) throw new InvalidRequest("The transaction does not need a signature from this account.");
  const maySkipSequence = content.sourceAccount === account && (content.conditions?.minSeqNum ?? null) !== null;
  const details = [
    { ...detail("Transaction account", content.source), isNotable: content.source !== account },
    describeMemo(content.memo),
    ...describeTimes(content.timeBounds),
    ...(content.conditions ? describeConditions(content.conditions).map((condition) => ({ ...condition, isNotable: true })) : []),
    notable("Sequence number", content.sequence),
    ...(content.soroban ? describeResources(content.soroban) : []),
    detail("Signatures already present", content.signatures),
  ];
  const steps = content.operations.map((operation, index) => {
    const step = describeStep(operation, content, account);
    return index === 0 && maySkipSequence ? { ...step, danger: warnings(new Set([Danger.sequence, ...(step.danger ? [step.danger] : [])])) } : step;
  });
  return { kind: "transaction", envelope: encoded, review: { address: account, fee: `${units(BigInt(content.fee))} XLM`, details, steps } };
}

function decodeAuthorization(encoded: string, account: string): Decoded {
  const preimage = parse<xdr.HashIdPreimage>(xdr.HashIdPreimage, encoded, "The authorization could not be read.");
  if (preimage.type !== "envelopeTypeSorobanAuthorization" && preimage.type !== "envelopeTypeSorobanAuthorizationWithAddress") {
    throw new InvalidRequest("Only contract authorizations can be signed.");
  }
  const isBound = preimage.type === "envelopeTypeSorobanAuthorizationWithAddress";
  const content = isBound ? preimage.sorobanAuthorizationWithAddress : preimage.sorobanAuthorization;
  if (toHex(content.networkId.toBytes()) !== toHex(hash(network.passphrase))) throw new InvalidRequest("The authorization is for another network.");
  if (isBound && plainAddress(preimage.sorobanAuthorizationWithAddress.address) !== account) {
    throw new InvalidRequest("The authorization is for another account.");
  }
  const scope: CallScope = { account, dangers: new Set() };
  const call = describeTree(content.invocation, scope, false);
  const details = [
    { ...detail("Authorizing account", isBound ? account : "The request does not name the account it is for."), isNotable: !isBound },
    notable("Valid until ledger", content.signatureExpirationLedger),
    detail("Nonce", content.nonce),
  ];
  const step: Step = { title: `Authorize ${call.name}`, plain: plainTree(call), details: callDetails(call), calls: call.calls, danger: warnings(scope.dangers) };
  return { kind: "authEntry", preimage, review: { address: account, fee: undefined, details, steps: [step] } };
}

export function decodeRequest(request: SignRequest): Decoded {
  const { kind, xdr: encoded, address, networkPassphrase } = request;
  if (networkPassphrase !== network.passphrase) throw new InvalidRequest("The request is for another network. This wallet only works on testnet.");
  if (!StrKey.isValidEd25519PublicKey(address)) throw new InvalidRequest("The account address is not valid.");
  if (typeof encoded !== "string" || encoded.length === 0) throw new InvalidRequest("The request has nothing to sign.");
  if (encoded.length > MAXIMUM_XDR_LENGTH) throw new InvalidRequest("The request is too large.");
  try {
    if (kind === "transaction") return decodeTransaction(encoded, address);
    if (kind === "authEntry") return decodeAuthorization(encoded, address);
  } catch (error) {
    throw error instanceof InvalidRequest ? error : new InvalidRequest("The request could not be read.");
  }
  throw new InvalidRequest("The request is of an unknown kind.");
}

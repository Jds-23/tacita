import { Address, SignerKey, StrKey, encodeMuxedAccountToAddress, hash, scValToBigInt, type xdr } from "@stellar/stellar-sdk";
import { formatUnits } from "../amount";
import { toHex } from "../chain/events";
import { assets, contracts, nativeAsset } from "../config";
import { PRODUCT_NAME } from "../product";
import { InvalidRequest } from "./channel";

const MAXIMUM_VALUE_DEPTH = 32;
const MAXIMUM_PREDICATE_DEPTH = 8;
const MILLISECONDS = 1_000;
const LATEST_DATE_SECONDS = 8_640_000_000_000n;
const HIDDEN_CHARACTERS = /[\p{C}\p{Default_Ignorable_Code_Point}\p{Zl}\p{Zp}\\]|(?! )\p{Zs}/gu;
const PLAIN_SYMBOL = /^(?!(?:true|false|void)$)[A-Za-z_][A-Za-z0-9_]*$/;
const ASSET_CODE = /^[A-Za-z0-9]+$/;
const PADDING = /\0+$/;

const KNOWN_CONTRACTS: ReadonlyMap<string, string> = new Map([
  [contracts.pool, `${PRODUCT_NAME} pool`],
  [contracts.adapter, `${PRODUCT_NAME} swap adapter`],
  [contracts.verifier, `${PRODUCT_NAME} proof verifier`],
  [contracts.router, "Soroswap router"],
  ...assets.map(({ contract, code }) => [contract, `${code} token`] as const),
]);

type CreditCode = xdr.AssetCode4 | xdr.AssetCode12;
type AnyAsset = xdr.Asset | xdr.TrustLineAsset | xdr.ChangeTrustAsset;

export const printable = (text: string): string =>
  text.replace(HIDDEN_CHARACTERS, (character) => (character === "\\" ? "\\\\" : `\\u{${(character.codePointAt(0) ?? 0).toString(16)}}`));

export const hex = (bytes: Uint8Array): string => `0x${toHex(bytes)}`;

function decodeText(bytes: Uint8Array): string | undefined {
  try {
    return new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(bytes);
  } catch {
    return undefined;
  }
}

export function text(value: xdr.XdrString): string {
  const decoded = decodeText(value.bytes);
  return decoded === undefined ? `${hex(value.bytes)} (not text)` : printable(decoded);
}

export const quoted = (value: xdr.XdrString): string => {
  const decoded = decodeText(value.bytes);
  return decoded === undefined ? `${hex(value.bytes)} (not text)` : `"${printable(decoded).replaceAll('"', '\\"')}"`;
};

export function data(bytes: Uint8Array): string {
  const decoded = decodeText(bytes);
  return decoded ? `${hex(bytes)} (text: ${printable(decoded)})` : hex(bytes);
}

export const accountId = (key: xdr.PublicKey): string => StrKey.encodeEd25519PublicKey(key.ed25519.toBytes());

export const muxed = (account: xdr.MuxedAccount): string => encodeMuxedAccountToAddress(account);

export const baseAccount = (account: xdr.MuxedAccount): string =>
  StrKey.encodeEd25519PublicKey((account.type === "keyTypeEd25519" ? account.ed25519 : account.med25519.ed25519).toBytes());

export const plainAddress = (address: xdr.ScAddress): string => Address.fromScAddress(address).toString();

export function named(address: string): string {
  const name = KNOWN_CONTRACTS.get(address);
  return name ? `${address} (${name})` : address;
}

export const balanceId = (id: xdr.ClaimableBalanceId): string => toHex(id.toXdr());

export const signerKey = (key: xdr.SignerKey): string => SignerKey.encodeSignerKey(key);

export const assetCode = (value: CreditCode): string => {
  const bytes = value.toBytes();
  const decoded = decodeText(bytes);
  if (decoded === undefined) return `malformed code ${hex(bytes)}`;
  const code = decoded.replace(PADDING, "");
  return ASSET_CODE.test(code) ? code : `malformed code "${printable(code)}"`;
};

export function asset(value: AnyAsset): string {
  switch (value.type) {
    case "assetTypeNative":
      return "XLM (native)";
    case "assetTypeCreditAlphanum4":
      return `${assetCode(value.alphaNum4.assetCode)} issued by ${accountId(value.alphaNum4.issuer)}`;
    case "assetTypeCreditAlphanum12":
      return `${assetCode(value.alphaNum12.assetCode)} issued by ${accountId(value.alphaNum12.issuer)}`;
    case "assetTypePoolShare": {
      if ("liquidityPoolId" in value) return `shares of liquidity pool ${toHex(value.liquidityPoolId.toBytes())}`;
      const { assetA, assetB, fee } = value.liquidityPool.constantProduct;
      return `shares of the liquidity pool of ${asset(assetA)} and ${asset(assetB)} with a fee of ${fee} basis points`;
    }
  }
}

export const units = (value: bigint): string => (value < 0n ? `-${formatUnits(-value, nativeAsset)}` : formatUnits(value, nativeAsset));

export const amount = (value: bigint, of: AnyAsset): string => `${units(value)} ${asset(of)}`;

export const price = ({ n, d }: xdr.Price): string => (d === 0 ? `${n}/${d}` : `${n}/${d} (about ${n / d})`);

export const duration = (seconds: bigint): string => `${seconds} seconds`;

export function moment(seconds: bigint): string {
  if (seconds < 0n || seconds > LATEST_DATE_SECONDS) return `Unix time ${seconds}`;
  return `${new Date(Number(seconds) * MILLISECONDS).toISOString()} (Unix time ${seconds})`;
}

export function flags(bits: number, names: ReadonlyMap<number, string>): string {
  const known = [...names].filter(([bit]) => (bits & bit) !== 0);
  const rest = known.reduce((left, [bit]) => left - bit, bits);
  const listed = [...known.map(([, name]) => name), ...(rest === 0 ? [] : [`unknown ${rest}`])];
  return listed.length > 0 ? `${bits} (${listed.join(", ")})` : String(bits);
}

export function predicate(value: xdr.ClaimPredicate | null, depth = 0): string {
  if (depth > MAXIMUM_PREDICATE_DEPTH) throw new InvalidRequest("A claim condition is nested too deeply.");
  if (value === null) return "nothing";
  const join = (values: readonly xdr.ClaimPredicate[], word: string): string =>
    values.length === 0 ? `empty "${word}"` : `(${values.map((inner) => predicate(inner, depth + 1)).join(` ${word} `)})`;
  switch (value.type) {
    case "claimPredicateUnconditional":
      return "at any time";
    case "claimPredicateAnd":
      return join(value.andPredicates, "and");
    case "claimPredicateOr":
      return join(value.orPredicates, "or");
    case "claimPredicateNot":
      return `not ${predicate(value.notPredicate, depth + 1)}`;
    case "claimPredicateBeforeAbsoluteTime":
      return `before ${moment(value.absBefore)}`;
    case "claimPredicateBeforeRelativeTime":
      return `within ${duration(value.relBefore)} of its creation`;
  }
}

export function executable(value: xdr.ContractExecutable): string {
  switch (value.type) {
    case "contractExecutableWasm":
      return `code with hash ${toHex(value.wasmHash.toBytes())}`;
    case "contractExecutableStellarAsset":
      return "the built-in token contract";
    case "contractExecutableExternalRef":
      return `code kept by ${named(plainAddress(value.externalRef.executableOwner))} under ${quoted(value.externalRef.tag)}`;
  }
}

const mapEntries = (entries: readonly xdr.ScMapEntry[], depth: number): string =>
  `{${entries.map(({ key, val }) => `${scValue(key, depth + 1)}: ${scValue(val, depth + 1)}`).join(", ")}}`;

export function scValue(value: xdr.ScVal, depth = 0): string {
  if (depth > MAXIMUM_VALUE_DEPTH) throw new InvalidRequest("A contract argument is nested too deeply.");
  switch (value.type) {
    case "scvBool":
      return String(value.b);
    case "scvVoid":
      return "void";
    case "scvU32":
    case "scvI32":
    case "scvU64":
    case "scvI64":
    case "scvU128":
    case "scvI128":
    case "scvU256":
    case "scvI256":
      return scValToBigInt(value).toString();
    case "scvTimepoint":
      return moment(value.timepoint);
    case "scvDuration":
      return duration(value.duration);
    case "scvBytes":
      return hex(value.bytes.toBytes());
    case "scvString":
      return quoted(value.str);
    case "scvSymbol": {
      const symbol = text(value.sym);
      return PLAIN_SYMBOL.test(symbol) ? symbol : `symbol ${quoted(value.sym)}`;
    }
    case "scvVec":
      return value.vec === null ? "empty vector" : `[${value.vec.map((item) => scValue(item, depth + 1)).join(", ")}]`;
    case "scvMap":
      return value.map === null ? "empty map" : mapEntries(value.map, depth);
    case "scvAddress":
      return named(plainAddress(value.address));
    case "scvError":
      return value.error.type === "sceContract" ? `contract error ${value.error.contractCode}` : `error ${value.error.type} ${value.error.code.name}`;
    case "scvContractInstance":
      return `contract instance of ${executable(value.instance.executable)} with storage ${mapEntries(value.instance.storage ?? [], depth)}`;
    case "scvLedgerKeyContractInstance":
      return "contract instance key";
    case "scvLedgerKeyNonce":
      return `nonce key ${value.nonceKey.nonce}`;
    case "scvExecutableTag":
      return `executable tag ${quoted(value.executableTag)}`;
  }
}

export function ledgerKey(key: xdr.LedgerKey): string {
  switch (key.type) {
    case "account":
      return `account ${accountId(key.account.accountId)}`;
    case "trustline":
      return `trustline of ${accountId(key.trustLine.accountId)} for ${asset(key.trustLine.asset)}`;
    case "offer":
      return `offer ${key.offer.offerId} of ${accountId(key.offer.sellerId)}`;
    case "data":
      return `data entry ${quoted(key.data.dataName)} of ${accountId(key.data.accountId)}`;
    case "claimableBalance":
      return `claimable balance ${balanceId(key.claimableBalance.balanceId)}`;
    case "liquidityPool":
      return `liquidity pool ${toHex(key.liquidityPool.liquidityPoolId.toBytes())}`;
    case "contractData":
      return `${key.contractData.durability.name} data of ${named(plainAddress(key.contractData.contract))} at ${scValue(key.contractData.key)}`;
    case "contractCode":
      return `contract code ${toHex(key.contractCode.hash.toBytes())}`;
    case "configSetting":
      return `network setting ${key.configSetting.configSettingId.name}`;
    case "ttl":
      return `lifetime of ledger entry ${toHex(key.ttl.keyHash.toBytes())}`;
  }
}

export const wasmSummary = (wasm: Uint8Array): string => `${wasm.length} bytes with hash ${toHex(hash(wasm))}`;

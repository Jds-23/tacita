import deployment from "../../../deployments/testnet.json";
import type { PoolConfig } from "./wasm/client_wasm.js";

export interface Asset {
  readonly id: number;
  readonly code: string;
  readonly contract: string;
  readonly decimals: number;
}

const NATIVE_CODE = "XLM";
const FIXTURE_URL = "http://127.0.0.1:8799";
const EXPLORER_URL = "https://stellar.expert/explorer/testnet";

export const isFixture = __FIXTURE__;
export const endpoints = __FIXTURE__
  ? { rpc: [`${FIXTURE_URL}/rpc`], relayer: FIXTURE_URL, indexer: FIXTURE_URL, faucet: FIXTURE_URL }
  : { rpc: deployment.rpc_urls, relayer: __RELAYER_URL__, indexer: __INDEXER_URL__, faucet: __FAUCET_URL__ };
export const hasFaucet = endpoints.faucet !== "";
export const walletConnectId = __WALLETCONNECT_ID__;
export const walletConnectRelay = __WALLETCONNECT_RELAY__;
export const hasWalletConnect = walletConnectId !== "";

export const rpcHosts: readonly string[] = endpoints.rpc.map((url) => new URL(url).host);
export const network = { passphrase: deployment.network_passphrase, id: deployment.network_id } as const;
export const contracts = {
  pool: deployment.pool,
  verifier: deployment.verifier,
  adapter: deployment.adapter,
  router: deployment.soroswap.router,
  firstLedger: deployment.deployed_ledger,
  viewer: deployment.admin,
} as const;
export const poolConfig: PoolConfig = { network_id: network.id, pool: contracts.pool, verifier: contracts.verifier };
export const assets: readonly Asset[] = deployment.assets;

export function assetById(id: number): Asset {
  const asset = assets.find((listed) => listed.id === id);
  if (!asset) throw new Error(`asset ${id} is not listed in this deployment`);
  return asset;
}

const native = assets.find(({ code }) => code === NATIVE_CODE);
if (!native) throw new Error("the deployment does not list the network token");
export const nativeAsset: Asset = native;

export const blendPools: ReadonlyMap<string, string> = new Map([
  ["CB3447A446DY3USGWPIDXTNQHF5EX24XDQA2EN6TAZP62JTPBTNOA52Q", "Blend testnet pool v2.1"],
  ["CCEBVDYM32YNYCVNRXQKDFFPISJJCV557CDZEIRBEE4NCV4KHPQ44HGF", "Blend testnet pool v2"],
]);

export const testRunLinks = {
  swap: `${EXPLORER_URL}/tx/${__TEST_RUN__.swap}`,
  tampered: `${EXPLORER_URL}/tx/${__TEST_RUN__.tampered}`,
} as const;

export const explorerLink = (kind: "tx" | "contract" | "account", id: string): string | undefined =>
  isFixture ? undefined : `${EXPLORER_URL}/${kind}/${id}`;

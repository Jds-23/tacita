import { createHash } from "node:crypto";
import { basename } from "node:path";
import { fileURLToPath } from "node:url";
import react from "@vitejs/plugin-react";
import { type Plugin, defineConfig } from "vite";
import deployment from "../../deployments/testnet.json" with { type: "json" };
import testRun from "../../deployments/testnet-results.json" with { type: "json" };
import { PRODUCT_NAME } from "./src/product.ts";

const TESTNET_PASSPHRASE = "Test SDF Network ; September 2015";
const LOCAL_RELAYER = "http://127.0.0.1:8702";
const LOCAL_INDEXER = "http://127.0.0.1:8701";
const LOCAL_FAUCET = "http://127.0.0.1:8703";
const FIXTURE_MODE = "fixture";
const FIXTURE_PORT = 8799;
const WALLET_PAGE = "index.html";
const PAGES = [WALLET_PAGE, "connect.html"];
const WALLETCONNECT_ID = "9270e0a0c9a384a30c40c5b404b50f89";
const WALLETCONNECT_RELAY = "wss://relay.walletconnect.org";
const WALLETCONNECT_VERIFIER = "https://verify.walletconnect.org";
const THEME_SCRIPT = `document.documentElement.dataset.theme=localStorage.getItem("theme")??(matchMedia("(prefers-color-scheme: dark)").matches?"dark":"light")`;

const repository = fileURLToPath(new URL("../..", import.meta.url));
const relayerUrl = process.env.WEB_RELAYER_URL ?? LOCAL_RELAYER;
const indexerUrl = process.env.WEB_INDEXER_URL ?? LOCAL_INDEXER;
const faucetUrl = process.env.WEB_FAUCET_URL ?? LOCAL_FAUCET;
const walletConnectId = process.env.WEB_WALLETCONNECT_ID ?? WALLETCONNECT_ID;
const walletConnectRelay = process.env.WEB_WALLETCONNECT_RELAY ?? WALLETCONNECT_RELAY;
const fixtureUrl = `http://127.0.0.1:${process.env.FIXTURE_PORT ?? FIXTURE_PORT}`;

const isLoopback = ["127.0.0.1", "localhost"].includes(new URL(walletConnectRelay).hostname);
if (!walletConnectRelay.startsWith("wss://") && !isLoopback) throw new Error("the WalletConnect relay needs a wss address");

function testRunTransaction(step: string): string {
  const hash = testRun.find((entry) => entry.step === step)?.measured?.hash;
  if (!hash) throw new Error(`the recorded test run has no ${step}`);
  return hash;
}

function contentPolicy(page: string): string {
  const isRelayed = page === WALLET_PAGE && walletConnectId !== "";
  const scriptHash = createHash("sha256").update(THEME_SCRIPT).digest("base64");
  const connectUrls = isRelayed ? [walletConnectRelay, WALLETCONNECT_VERIFIER] : [];
  const origins = [...deployment.rpc_urls, relayerUrl, indexerUrl, faucetUrl, ...connectUrls].filter((url) => url !== "").map((url) => new URL(url).origin);
  return [
    "default-src 'self'",
    `script-src 'self' 'wasm-unsafe-eval' 'sha256-${scriptHash}'`,
    "style-src 'self' 'unsafe-inline'",
    "img-src 'self' data:",
    `connect-src 'self' ${origins.join(" ")}`,
    `worker-src 'self'${isRelayed ? " data:" : ""}`,
    "object-src 'none'",
    "base-uri 'none'",
    "form-action 'none'",
  ].join("; ");
}

function page(isBuild: boolean): Plugin {
  return {
    name: "page",
    transformIndexHtml: {
      order: "pre",
      handler: (html, { filename }) => ({
        html: html.replaceAll("%PRODUCT_NAME%", PRODUCT_NAME),
        tags: [
          ...(isBuild
            ? [{ tag: "meta", attrs: { "http-equiv": "Content-Security-Policy", content: contentPolicy(basename(filename)) }, injectTo: "head-prepend" as const }]
            : []),
          { tag: "script", children: THEME_SCRIPT, injectTo: "head" as const },
        ],
      }),
    },
  };
}

export default defineConfig(({ command, mode }) => {
  if (deployment.network_passphrase !== TESTNET_PASSPHRASE) throw new Error("this prototype only runs on testnet");
  const isBuild = command === "build";
  if (isBuild && mode !== "production") throw new Error("only production mode can be built");
  const isFixture = !isBuild && mode === FIXTURE_MODE;
  return {
    base: "./",
    input: PAGES,
    plugins: [react(), page(isBuild)],
    define: {
      __FIXTURE__: JSON.stringify(isFixture),
      __FIXTURE_URL__: JSON.stringify(isFixture ? fixtureUrl : ""),
      __TEST_RUN__: JSON.stringify({
        swap: testRunTransaction("swap"),
        tampered: testRunTransaction("submitted swap with a substituted bought note"),
      }),
      __RELAYER_URL__: JSON.stringify(relayerUrl),
      __INDEXER_URL__: JSON.stringify(indexerUrl),
      __FAUCET_URL__: JSON.stringify(faucetUrl),
      __WALLETCONNECT_ID__: JSON.stringify(walletConnectId),
      __WALLETCONNECT_RELAY__: JSON.stringify(walletConnectRelay),
    },
    worker: { format: "es", rolldownOptions: { output: { codeSplitting: false } } },
    server: { host: "127.0.0.1", port: 5180, fs: { allow: [repository] } },
    build: { target: "es2022", chunkSizeWarningLimit: 1500 },
  };
});

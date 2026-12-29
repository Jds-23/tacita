import { Networks, StellarWalletsKit } from "@creit-tech/stellar-wallets-kit";
import { VarialModule } from "@creit-tech/stellar-wallets-kit/modules/varial";
import { TacitaModule } from "@tacita/connect/wallets-kit";
import { NETWORK_PASSPHRASE, explorerUrl, sendPayment, sendSponsored, type Payment } from "./stellar.ts";

const LOCAL_WALLET_URL = "http://127.0.0.1:5180/connect.html";
const RECONNECT_HINT = "If you closed the Tacita window, press Connect wallet again.";

const walletUrl = new URL(import.meta.env.VITE_WALLET_URL ?? LOCAL_WALLET_URL);
if (walletUrl.origin === location.origin) throw new Error("the example must not share the wallet's origin");

async function walletConnectModules() {
  const projectId = import.meta.env.VITE_WALLETCONNECT_ID;
  if (!projectId) return [];
  element("connect", HTMLButtonElement).disabled = true;
  const { WalletConnectModule, WalletConnectTargetChain } = await import(
    "@creit-tech/stellar-wallets-kit/modules/wallet-connect"
  );
  const metadata = {
    name: "Tacita connect example",
    description: "A testnet app that asks a wallet for signatures",
    url: location.origin,
    icons: [],
  };
  return [new WalletConnectModule({ projectId, metadata, allowedChains: [WalletConnectTargetChain.TESTNET] })];
}

StellarWalletsKit.init({
  network: Networks.TESTNET,
  modules: [new VarialModule(), new TacitaModule({ walletUrl: walletUrl.href }), ...(await walletConnectModules())],
});

function element<T extends HTMLElement>(id: string, type: new () => T): T {
  const found = document.getElementById(id);
  if (!(found instanceof type)) throw new Error(`the page has no #${id}`);
  return found;
}

const connectButton = element("connect", HTMLButtonElement);
const disconnectButton = element("disconnect", HTMLButtonElement);
const payButton = element("pay", HTMLButtonElement);
const sponsoredButton = element("sponsored", HTMLButtonElement);
const destination = element("destination", HTMLInputElement);
const amount = element("amount", HTMLInputElement);
const account = element("account", HTMLOutputElement);
const paymentResult = element("payment-result", HTMLOutputElement);
const sponsoredResult = element("sponsored-result", HTMLOutputElement);

let address: string | undefined;
let busy = false;

function render(): void {
  connectButton.disabled = busy;
  disconnectButton.disabled = busy || !address;
  payButton.disabled = busy || !address;
  sponsoredButton.disabled = busy || !address;
}

function show(output: HTMLOutputElement, state: "busy" | "done" | "error", ...content: (string | Node)[]): void {
  output.dataset.state = state;
  delete output.dataset.hash;
  output.replaceChildren(...content);
}

function setAddress(next: string | undefined): void {
  address = next;
  show(account, "done", next ?? "Not connected");
  if (next) account.dataset.address = next;
  else delete account.dataset.address;
}

function errorText(error: unknown): string {
  const { message } = (error ?? {}) as { message?: unknown };
  return typeof message === "string" ? message : String(error);
}

async function askWallet<T>(request: Promise<T>): Promise<T> {
  try {
    return await request;
  } catch (error) {
    throw new Error(`${errorText(error)} ${RECONNECT_HINT}`);
  }
}

async function run(output: HTMLOutputElement, action: () => Promise<void>): Promise<void> {
  busy = true;
  render();
  try {
    await action();
  } catch (error) {
    show(output, "error", errorText(error));
  } finally {
    busy = false;
    render();
  }
}

function showTransaction(output: HTMLOutputElement, hash: string, ...details: string[]): void {
  const link = document.createElement("a");
  link.href = explorerUrl(hash);
  link.target = "_blank";
  link.rel = "noreferrer";
  link.textContent = hash;
  show(output, "done", "Confirmed on testnet: ", link, ...details);
  output.dataset.hash = hash;
}

function payment(from: string): Payment {
  return { from, to: destination.value.trim(), amount: amount.value.trim() };
}

connectButton.addEventListener("click", () => {
  void run(account, async () => setAddress((await StellarWalletsKit.authModal()).address));
});

disconnectButton.addEventListener("click", () => {
  void run(account, async () => {
    await StellarWalletsKit.disconnect();
    setAddress(undefined);
  });
});

payButton.addEventListener("click", () => {
  const from = address;
  if (!from) return;
  void run(paymentResult, async () => {
    show(paymentResult, "busy", "Approve the payment in the wallet window, then wait for Stellar.");
    const hash = await sendPayment(payment(from), async (transactionXdr) => {
      const signed = await askWallet(
        StellarWalletsKit.signTransaction(transactionXdr, { address: from, networkPassphrase: NETWORK_PASSPHRASE }),
      );
      return signed.signedTxXdr;
    });
    showTransaction(paymentResult, hash);
  });
});

sponsoredButton.addEventListener("click", () => {
  const from = address;
  if (!from) return;
  void run(sponsoredResult, async () => {
    show(sponsoredResult, "busy", "Preparing the sponsor account. Then approve in the wallet window and wait for Stellar.");
    const { hash, sponsor } = await sendSponsored(payment(from), async (preimageXdr) => {
      const signed = await askWallet(
        StellarWalletsKit.signAuthEntry(preimageXdr, { address: from, networkPassphrase: NETWORK_PASSPHRASE }),
      );
      return signed.signedAuthEntry;
    });
    showTransaction(sponsoredResult, hash, `. Fee paid by the sponsor ${sponsor}.`);
  });
});

render();

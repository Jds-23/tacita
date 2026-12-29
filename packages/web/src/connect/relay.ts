import { walletConnectId, walletConnectRelay } from "../config";
import { PRODUCT_NAME } from "../product";
import { type Attestation, type PublicKey, readAttestation } from "./attestation";

const SEND_LIMIT = 30_000;
const FAREWELL_LIMIT = 8_000;
const VERIFY_LIMIT = 8_000;
const DISCONNECTED: RpcError = { code: 6000, message: "User disconnected." };

export type Client = Awaited<ReturnType<(typeof import("@walletconnect/sign-client"))["SignClient"]["init"]>>;

export interface RpcError {
  readonly code: number;
  readonly message: string;
}

export interface Refusal {
  readonly id: number;
  readonly error: RpcError;
}

class Memory {
  readonly #items = new Map<string, unknown>();

  async getKeys(): Promise<string[]> {
    return [...this.#items.keys()];
  }

  async getEntries<Item>(): Promise<[string, Item][]> {
    return [...this.#items] as [string, Item][];
  }

  async getItem<Item>(key: string): Promise<Item | undefined> {
    return this.#items.get(key) as Item | undefined;
  }

  async setItem<Item>(key: string, value: Item): Promise<void> {
    this.#items.set(key, value);
  }

  async removeItem(key: string): Promise<void> {
    this.#items.delete(key);
  }
}

interface AttestationReader {
  validateAttestation: (token: string, key: PublicKey) => Promise<Attestation>;
}

const ignore = (): void => undefined;

function within<Value>(work: Promise<Value>, limit: number): Promise<Value> {
  let timer: number | undefined;
  const expired = new Promise<never>((_, reject) => {
    timer = window.setTimeout(() => reject(new Error(`no answer within ${limit} ms`)), limit);
  });
  return Promise.race([work, expired]).finally(() => window.clearTimeout(timer));
}

export class Relay {
  readonly client: Client;
  readonly #storagePrefix: string;
  readonly #onUndelivered: () => void;
  readonly #sending = new Set<Promise<void>>();

  static async open(onUndelivered: () => void): Promise<Relay> {
    const { SignClient } = await import("@walletconnect/sign-client");
    const storagePrefix = crypto.randomUUID();
    const client = await SignClient.init({
      projectId: walletConnectId,
      relayUrl: walletConnectRelay,
      metadata: {
        name: PRODUCT_NAME,
        description: "A wallet for Stellar testnet",
        url: window.location.origin,
        icons: [new URL("./icon.svg", window.location.href).href],
      },
      storage: new Memory(),
      customStoragePrefix: storagePrefix,
      signConfig: { disableRequestQueue: true },
      telemetryEnabled: false,
      logger: "silent",
    });
    return new Relay(client, storagePrefix, onUndelivered);
  }

  private constructor(client: Client, storagePrefix: string, onUndelivered: () => void) {
    this.client = client;
    this.#storagePrefix = storagePrefix;
    this.#onUndelivered = onUndelivered;
    this.#watchDelivery();
    this.#boundVerification();
  }

  get isConnected(): boolean {
    return this.client.core.relayer.connected;
  }

  ownsSession(topic: string): boolean {
    return this.client.session.keys.includes(topic);
  }

  async approve(id: number, namespaces: Parameters<Client["approve"]>[0]["namespaces"]): Promise<void> {
    await within(this.client.approve({ id, namespaces }), SEND_LIMIT);
  }

  async refuse(topic: string, id: number, error: RpcError): Promise<void> {
    await this.client.respond({ topic, response: { id, jsonrpc: "2.0", error } });
  }

  async close(approving: Promise<void> | undefined, refusal: Refusal | undefined): Promise<void> {
    await within(this.#sayGoodbye(approving, refusal), FAREWELL_LIMIT).catch(ignore);
    const { heartbeat, relayer } = this.client.core;
    heartbeat.stop();
    heartbeat.events.removeAllListeners();
    relayer.transportOpen = async () => undefined;
    relayer.on("relayer_connect", () => void relayer.transportClose().catch(ignore));
    await relayer.transportClose().catch(ignore);
    const globalCore = `_walletConnectCore_${this.#storagePrefix}`;
    for (const name of [globalCore, `${globalCore}_count`, "downloadLogsBlobInBrowser"]) Reflect.deleteProperty(globalThis, name);
  }

  async #sayGoodbye(approving: Promise<void> | undefined, refusal: Refusal | undefined): Promise<void> {
    await approving?.catch(ignore);
    if (refusal) await this.client.reject({ id: refusal.id, reason: refusal.error }).catch(ignore);
    await Promise.allSettled(this.client.session.keys.map((topic) => this.client.disconnect({ topic, reason: DISCONNECTED })));
    await Promise.allSettled(this.#sending);
  }

  #watchDelivery(): void {
    const { relayer } = this.client.core;
    const publish = relayer.publish.bind(relayer);
    relayer.publish = (topic, message, { tvf, ...options } = {}) => {
      const sent = within(publish(topic, message, { ...options, internal: { ...options.internal, throwOnFailedPublish: true } }), SEND_LIMIT);
      this.#sending.add(sent);
      sent.catch(this.#onUndelivered).finally(() => this.#sending.delete(sent));
      return sent;
    };
  }

  #boundVerification(): void {
    const { verify } = this.client.core;
    (verify as unknown as AttestationReader).validateAttestation = readAttestation;
    const resolve = verify.resolve.bind(verify);
    verify.resolve = (parameters) => within(resolve({ ...parameters, hash: "" }), VERIFY_LIMIT);
  }
}

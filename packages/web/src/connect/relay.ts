import { SignClient } from "@walletconnect/sign-client";
import { walletConnectId, walletConnectRelay } from "../config";
import { PRODUCT_NAME } from "../product";
import type { Carried, Identity, Refusal, RpcError } from "./relay-channel";

const SEND_LIMIT = 30_000;
const FAREWELL_LIMIT = 8_000;
const DISCONNECTED: RpcError = { code: 6000, message: "User disconnected." };

export type Client = Awaited<ReturnType<typeof SignClient.init>>;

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

interface CarriedResult {
  readonly origin: string;
  readonly isScam: Carried;
  readonly isVerified: boolean;
}

interface TokenCarrier {
  resolve: (message: { readonly attestationId?: string; readonly encryptedId?: string }) => Promise<CarriedResult | undefined>;
}

export const carriedBy = ({ verified }: { readonly verified: { readonly isScam?: unknown } }): unknown => verified.isScam;

const ignore = (): void => undefined;

function within<Value>(work: Promise<Value>, limit: number): Promise<Value> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const expired = new Promise<never>((_, reject) => {
    timer = setTimeout(() => reject(new Error(`no answer within ${limit} ms`)), limit);
  });
  return Promise.race([work, expired]).finally(() => clearTimeout(timer));
}

export class Relay {
  readonly client: Client;
  readonly #onUndelivered: () => void;
  readonly #sending = new Set<Promise<void>>();

  static async open({ url, icon }: Identity, onUndelivered: () => void): Promise<Relay> {
    const client = await SignClient.init({
      projectId: walletConnectId,
      relayUrl: walletConnectRelay,
      metadata: {
        name: PRODUCT_NAME,
        description: "A wallet for Stellar testnet",
        url,
        icons: [icon],
      },
      storage: new Memory(),
      customStoragePrefix: crypto.randomUUID(),
      signConfig: { disableRequestQueue: true },
      telemetryEnabled: false,
      logger: "silent",
    });
    return new Relay(client, onUndelivered);
  }

  private constructor(client: Client, onUndelivered: () => void) {
    this.client = client;
    this.#onUndelivered = onUndelivered;
    this.#watchDelivery();
    this.#carryAttestations();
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

  #carryAttestations(): void {
    (this.client.core.verify as unknown as TokenCarrier).resolve = async ({ attestationId, encryptedId }) =>
      attestationId && encryptedId ? { origin: "", isScam: { token: attestationId, messageId: encryptedId }, isVerified: false } : undefined;
  }
}

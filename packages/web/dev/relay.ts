import type { ServerWebSocket } from "bun";

const HOST = "127.0.0.1";
const DEFAULT_PORT = 8798;

interface Published {
  readonly topic: string;
  readonly message: string;
  readonly tag: number;
  readonly publishedAt: number;
  readonly attestation: unknown;
}

interface Call {
  readonly id: number;
  readonly method?: string;
  readonly params?: Record<string, unknown>;
}

const Tag = { propose: 1100, proposeAnswer: 1101, settle: 1102 } as const;

type Socket = ServerWebSocket<Set<string>>;

const sockets = new Set<Socket>();
const kept: Published[] = [];
let nextId = 1;

function deliver(socket: Socket, data: Published): void {
  const params = { id: data.topic, data };
  socket.send(JSON.stringify({ id: Date.now() * 1_000 + nextId++, jsonrpc: "2.0", method: "irn_subscription", params }));
}

function publish(sender: Socket, topic: unknown, message: unknown, tag: unknown, attestation?: unknown): true {
  const data = { topic: String(topic), message: String(message), tag: Number(tag), publishedAt: Date.now(), attestation };
  kept.push(data);
  for (const socket of sockets) if (socket !== sender && socket.data.has(data.topic)) deliver(socket, data);
  return true;
}

function subscribe(socket: Socket, topic: string): string {
  const isNew = !socket.data.has(topic);
  socket.data.add(topic);
  if (isNew) for (const data of kept.filter((message) => message.topic === topic)) deliver(socket, data);
  return topic;
}

function answer(socket: Socket, method: string, params: Record<string, unknown>): unknown {
  switch (method) {
    case "irn_publish":
      return publish(socket, params.topic, params.message, params.tag, params.attestation);
    case "irn_subscribe":
      return subscribe(socket, String(params.topic));
    case "irn_batchSubscribe":
      return (params.topics as string[]).map((topic) => subscribe(socket, topic));
    case "irn_unsubscribe":
      return socket.data.delete(String(params.topic));
    case "irn_batchFetchMessages":
      return { messages: [], hasMore: false };
    case "wc_proposeSession":
      subscribe(socket, String(params.pairingTopic));
      return publish(socket, params.pairingTopic, params.sessionProposal, Tag.propose, params.attestation);
    case "wc_approveSession":
      subscribe(socket, String(params.sessionTopic));
      publish(socket, params.pairingTopic, params.sessionProposalResponse, Tag.proposeAnswer);
      return publish(socket, params.sessionTopic, params.sessionSettlementRequest, Tag.settle);
    default:
      throw new Error(`the fixture relay does not know ${method}`);
  }
}

const server = Bun.serve<Set<string>, never>({
  hostname: HOST,
  port: Number(process.env.RELAY_PORT ?? DEFAULT_PORT),
  fetch: (request, bun) => (bun.upgrade(request, { data: new Set<string>() }) ? undefined : new Response("fixture relay")),
  websocket: {
    open: (socket) => void sockets.add(socket),
    close: (socket) => void sockets.delete(socket),
    message: (socket, text) => {
      const { id, method, params } = JSON.parse(String(text)) as Call;
      if (!method) return;
      try {
        socket.send(JSON.stringify({ id, jsonrpc: "2.0", result: answer(socket, method, params ?? {}) }));
      } catch (error) {
        console.error(error);
        socket.send(JSON.stringify({ id, jsonrpc: "2.0", error: { code: -32601, message: String(error) } }));
      }
    },
  },
});
console.log(`fixture WalletConnect relay on ws://${HOST}:${server.port}`);

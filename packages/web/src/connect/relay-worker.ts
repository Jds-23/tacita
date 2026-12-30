import { Relay, carriedBy } from "./relay";
import type { Identity, RelayCommand, RelayEvent } from "./relay-channel";

interface WorkerScope {
  onmessage: ((event: MessageEvent<RelayCommand>) => void) | null;
  postMessage(message: RelayEvent): void;
}

const scope = globalThis as unknown as WorkerScope;
let opening: Promise<Relay> | undefined;
let approving: Promise<void> | undefined;

const tell = (event: RelayEvent): void => scope.postMessage(event);
const undelivered = (): void => tell({ kind: "undelivered" });

async function start(identity: Identity): Promise<Relay> {
  const relay = await Relay.open(identity, undelivered);
  const { client } = relay;
  client.core.relayer.on("relayer_connect", () => tell({ kind: "reached" }));
  client.on("session_proposal", ({ id, params, verifyContext }) => tell({ kind: "proposal", id, parameters: params, attestation: carriedBy(verifyContext) }));
  client.on("session_request", ({ id, topic, params, verifyContext }) => {
    if (relay.ownsSession(topic)) tell({ kind: "request", id, topic, parameters: params, attestation: carriedBy(verifyContext) });
  });
  client.on("session_request_expire", ({ id }) => tell({ kind: "expired", id }));
  client.on("session_delete", () => tell({ kind: "over" }));
  client.on("session_expire", () => tell({ kind: "over" }));
  if (client.core.relayer.connected) tell({ kind: "reached" });
  return relay;
}

async function follow(command: Exclude<RelayCommand, { kind: "start" }>): Promise<void> {
  const relay = await opening?.catch(() => undefined);
  if (command.kind === "close") {
    await relay?.close(approving, command.refusal);
    return tell({ kind: "closed" });
  }
  if (!relay) return;
  switch (command.kind) {
    case "approve":
      approving = relay.approve(command.id, command.namespaces);
      return approving.then(
        () => tell({ kind: "approved" }),
        () => tell({ kind: "unapproved" }),
      );
    case "reject":
      return relay.client.reject({ id: command.id, reason: command.error }).catch(undelivered);
    case "refuse":
      return relay.refuse(command.topic, command.id, command.error).catch(undelivered);
    case "respond":
      return relay.client.respond({ topic: command.topic, response: { id: command.id, jsonrpc: "2.0", result: command.result } }).catch(undelivered);
  }
}

scope.onmessage = ({ data }) => {
  if (data.kind !== "start") return void follow(data);
  opening = start(data.identity);
  opening.then(({ client }) => client.pair({ uri: data.link })).catch(() => tell({ kind: "unreachable" }));
};

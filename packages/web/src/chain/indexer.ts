import { endpoints } from "../config";
import { Malformed } from "../errors";
import type { PoolEvent } from "../wasm/client_wasm.js";
import { requestJson } from "./http";

const EVENTS_PER_PAGE = 256;
const MAXIMUM_PAGES = 10_000;

interface EventsPage {
  readonly next_index: number;
  readonly events: PoolEvent[];
}

export const leafCount = (event: PoolEvent): number => (event.operation === "deposit" ? 1 : event.commitments.length);

function isPage(value: unknown): value is EventsPage {
  const page = value as Partial<EventsPage> | null;
  return Number.isInteger(page?.next_index) && Array.isArray(page?.events);
}

export async function eventsFromIndexer(from: number): Promise<PoolEvent[]> {
  const events: PoolEvent[] = [];
  let next = from;
  for (let page = 0; page < MAXIMUM_PAGES; page += 1) {
    const answer = await requestJson("indexer", `${endpoints.indexer}/v1/events?from=${next}&limit=${EVENTS_PER_PAGE}`);
    if (!isPage(answer)) throw new Malformed("indexer");
    const last = answer.events.at(-1);
    if (!last) return events;
    const after = last.first_leaf + leafCount(last);
    if (!(after > next)) throw new Malformed("indexer");
    next = after;
    events.push(...answer.events);
    if (next >= answer.next_index) return events;
  }
  throw new Malformed("indexer");
}

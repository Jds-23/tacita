import { Malformed, Refused, type ServiceName, Unreachable, isRefusal } from "../errors";

const TIMEOUT_MILLISECONDS = 20_000;

async function parseJson(response: Response, service: ServiceName): Promise<unknown> {
  try {
    return await response.json();
  } catch {
    throw new Malformed(service);
  }
}

export async function requestJson(service: ServiceName, url: string, body?: unknown): Promise<unknown> {
  let response: Response;
  try {
    response = await fetch(url, {
      ...(body === undefined ? {} : { method: "POST", body: JSON.stringify(body), headers: { "content-type": "application/json" } }),
      redirect: "error",
      credentials: "omit",
      cache: "no-store",
      signal: AbortSignal.timeout(TIMEOUT_MILLISECONDS),
    });
  } catch {
    throw new Unreachable(service);
  }
  const answer = await parseJson(response, service);
  if (response.ok) return answer;
  const code = (answer as { error?: unknown } | null)?.error;
  throw isRefusal(code) ? new Refused(service, code) : new Malformed(service);
}

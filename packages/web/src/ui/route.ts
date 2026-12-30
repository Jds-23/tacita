import { useSyncExternalStore } from "react";

export const PAGES = ["overview", "send", "receive", "shield", "unshield", "swap", "connect", "accounts", "activity", "settings"] as const;
export type Page = (typeof PAGES)[number];

export interface Route {
  readonly page: Page;
  readonly detail: string;
}

const HOME: Page = "overview";
const SEPARATOR = "/";

function subscribe(listener: () => void): () => void {
  window.addEventListener("hashchange", listener);
  return () => window.removeEventListener("hashchange", listener);
}

const currentHash = (): string => window.location.hash;

export function useRoute(): Route {
  const [name, detail = ""] = useSyncExternalStore(subscribe, currentHash).slice(1).split(SEPARATOR);
  const page = PAGES.find((known) => known === name);
  return page ? { page, detail } : { page: HOME, detail: "" };
}

export const hrefOf = (page: Page, detail = ""): string => `#${page}${detail && SEPARATOR + detail}`;

export function goTo(page: Page, detail = ""): void {
  window.location.hash = hrefOf(page, detail);
}

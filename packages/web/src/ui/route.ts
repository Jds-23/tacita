import { useSyncExternalStore } from "react";

export const PAGES = ["overview", "send", "receive", "shield", "unshield", "swap", "accounts", "activity", "settings"] as const;
export type Page = (typeof PAGES)[number];

const HOME: Page = "overview";

function subscribe(listener: () => void): () => void {
  window.addEventListener("hashchange", listener);
  return () => window.removeEventListener("hashchange", listener);
}

function currentPage(): Page {
  const name = window.location.hash.slice(1);
  return PAGES.find((page) => page === name) ?? HOME;
}

export const usePage = (): Page => useSyncExternalStore(subscribe, currentPage);

export const hrefOf = (page: Page): string => `#${page}`;

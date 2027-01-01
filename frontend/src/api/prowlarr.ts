// The administrator's Prowlarr connection and search. The API key is sent when it is
// saved, and is never kept, returned or logged here.

import { call, CHANGE } from "./session";

/** Prowlarr asks every indexer before it answers. */
const PATIENCE_MS = 60_000;

export interface Release {
  title: string;
  indexer: string;
  size: string | null;
  seeders: number | null;
  leechers: number | null;
  age_days: number | null;
  /** To send it to qBittorrent; null where that cannot be done. */
  id: string | null;
}

export type Reply<T> =
  | { kind: "ok"; value: T }
  | { kind: "ended" }
  /** The server's own words, or ours when it gave none. */
  | { kind: "problem"; message: string };

const NO_ANSWER = "Mediarr did not answer. Try again.";

async function ask<T>(
  path: string,
  init: RequestInit,
  read: (body: unknown) => T | null,
  patience?: number,
): Promise<Reply<T>> {
  const response = await call(path, init, patience);
  if (response === null) return { kind: "problem", message: NO_ANSWER };
  if (response.status === 401) return { kind: "ended" };
  const body: unknown =
    response.status === 204 ? {} : await response.json().catch(() => null);
  if (response.ok) {
    const value = read(body);
    if (value !== null) return { kind: "ok", value };
    return { kind: "problem", message: NO_ANSWER };
  }
  const message = (body as { error?: { message?: unknown } } | null)?.error
    ?.message;
  return {
    kind: "problem",
    message: typeof message === "string" ? message : NO_ANSWER,
  };
}

function address(body: unknown): { url: string | null } | null {
  const url = (body as { url?: unknown } | null)?.url;
  return url === null || typeof url === "string" ? { url } : null;
}

const change = (body: object, signal?: AbortSignal): RequestInit => ({
  method: "POST",
  headers: { ...CHANGE, "Content-Type": "application/json" },
  body: JSON.stringify(body),
  signal: signal ?? null,
});

export const prowlarrAddress = () => ask("/api/v1/prowlarr", {}, address);

export const connectProwlarr = (url: string, api_key: string) =>
  ask("/api/v1/prowlarr", change({ url, api_key }), address, PATIENCE_MS);

export const forgetProwlarr = () =>
  ask("/api/v1/prowlarr", { method: "DELETE", headers: CHANGE }, () => true);

export const searchProwlarr = (query: string, signal: AbortSignal) =>
  ask(
    "/api/v1/search",
    change({ query }, signal),
    (body) => {
      const found = (body as { releases?: unknown } | null)?.releases;
      return Array.isArray(found) ? (found as Release[]) : null;
    },
    PATIENCE_MS,
  );

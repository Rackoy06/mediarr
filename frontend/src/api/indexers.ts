// The administrator's indexers and the search of them. An API key is sent when its
// indexer is added, and is never kept, returned or logged here.

import { call, CHANGE } from "./session";

/** A search waits for every indexer. */
const PATIENCE_MS = 60_000;

export interface Indexer {
  id: number;
  name: string;
  url: string;
  enabled: boolean;
}

export interface Release {
  title: string;
  indexer: string;
  size: string | null;
  seeders: number | null;
  age_days: number | null;
}

export interface Found {
  releases: Release[];
  failed: { indexer: string; message: string }[];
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
): Promise<Reply<T>> {
  const response = await call(path, init, PATIENCE_MS);
  if (response === null) return { kind: "problem", message: NO_ANSWER };
  if (response.status === 401) return { kind: "ended" };
  const body: unknown = await response.json().catch(() => null);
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

function list(body: unknown): Indexer[] | null {
  const found = (body as { indexers?: unknown } | null)?.indexers;
  return Array.isArray(found) ? (found as Indexer[]) : null;
}

function results(body: unknown): Found | null {
  const found = body as Partial<Found> | null;
  return Array.isArray(found?.releases) && Array.isArray(found.failed)
    ? (found as Found)
    : null;
}

const post = (body: object, signal?: AbortSignal): RequestInit => ({
  method: "POST",
  headers: { ...CHANGE, "Content-Type": "application/json" },
  body: JSON.stringify(body),
  signal: signal ?? null,
});

const one = (id: number) => `/api/v1/sources/${id}`;

export const indexers = () => ask("/api/v1/sources", {}, list);

export const addIndexer = (name: string, url: string, api_key: string) =>
  ask("/api/v1/sources", post({ name, url, api_key }), list);

export const switchIndexer = (id: number, enabled: boolean) =>
  ask(one(id), post({ enabled }), list);

export const testIndexer = (id: number) =>
  ask(`${one(id)}/test`, post({}), list);

export const removeIndexer = (id: number) =>
  ask(one(id), { method: "DELETE", headers: CHANGE }, list);

export const searchIndexers = (query: string, signal: AbortSignal) =>
  ask("/api/v1/search", post({ query }, signal), results);

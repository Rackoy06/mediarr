// The qBittorrent connection and the sending of a chosen release to it. The password
// is sent when it is saved, and is never kept, returned or logged here.

import type { Target } from "./library";
import { call, CHANGE } from "./session";

/** Sending waits for Prowlarr and qBittorrent. */
const PATIENCE_MS = 90_000;

export interface Categories {
  films: string;
  shows: string;
  anime: string;
}

export interface Downloader extends Categories {
  url: string | null;
}

/** What is being sent, which decides its category. */
export type Sort = "movie" | "show" | "anime";

export type Reply<T> =
  | { kind: "ok"; value: T }
  | { kind: "ended" }
  /** The server's own words, or ours when it gave none. */
  | { kind: "problem"; message: string };

const NO_ANSWER =
  "Mediarr did not answer. Look in qBittorrent before trying again.";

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

function downloaderOf(body: unknown): Downloader | null {
  const found = body as Partial<Downloader> | null;
  return typeof found?.films === "string" &&
    (found.url === null || typeof found.url === "string")
    ? (found as Downloader)
    : null;
}

function outcomeOf(body: unknown): "added" | "already" | null {
  const outcome = (body as { outcome?: unknown } | null)?.outcome;
  return outcome === "added" || outcome === "already" ? outcome : null;
}

const post = (body: object): RequestInit => ({
  method: "POST",
  headers: { ...CHANGE, "Content-Type": "application/json" },
  body: JSON.stringify(body),
});

export const downloader = () => ask("/api/v1/downloader", {}, downloaderOf);

export const connectDownloader = (
  url: string,
  username: string,
  password: string,
  categories: Categories,
) =>
  ask(
    "/api/v1/downloader",
    post({ url, username, password, ...categories }),
    downloaderOf,
  );

export const forgetDownloader = () =>
  ask(
    "/api/v1/downloader",
    { method: "DELETE", headers: CHANGE },
    downloaderOf,
  );

export const saveCategories = (categories: Categories) =>
  ask("/api/v1/downloader/categories", post({ ...categories }), downloaderOf);

export const download = (id: string, kind?: Sort, target?: Target) =>
  ask("/api/v1/downloads", post({ id, kind, target }), outcomeOf);

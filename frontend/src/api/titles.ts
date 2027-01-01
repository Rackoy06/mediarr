// Films and shows from TMDB. The token is sent when it is saved, and is never kept,
// returned or logged here.

import { call, CHANGE } from "./session";

const PATIENCE_MS = 30_000;

export interface Title {
  kind: "movie" | "show";
  id: number;
  title: string;
  year: number | null;
  overview: string;
  poster: string | null;
  anime: boolean;
}

export interface Season {
  number: number;
  name: string;
  episodes: number;
}

export interface Episode {
  number: number;
  name: string;
  aired: string | null;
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

const list =
  <T>(name: string) =>
  (body: unknown): T[] | null => {
    const found = (body as Record<string, unknown> | null)?.[name];
    return Array.isArray(found) ? (found as T[]) : null;
  };

function configured(body: unknown): boolean | null {
  const found = (body as { configured?: unknown } | null)?.configured;
  return typeof found === "boolean" ? found : null;
}

const post = (body: object, signal?: AbortSignal): RequestInit => ({
  method: "POST",
  headers: { ...CHANGE, "Content-Type": "application/json" },
  body: JSON.stringify(body),
  signal: signal ?? null,
});

export const metadata = () => ask("/api/v1/metadata", {}, configured);

export const saveToken = (token: string) =>
  ask("/api/v1/metadata", post({ token }), configured);

export const forgetToken = () =>
  ask("/api/v1/metadata", { method: "DELETE", headers: CHANGE }, configured);

export const searchTitles = (query: string, signal: AbortSignal) =>
  ask("/api/v1/titles", post({ query }, signal), list<Title>("titles"));

export const trendingTitles = () =>
  ask("/api/v1/titles/trending", {}, list<Title>("titles"));

export const seasonsOf = (show: number) =>
  ask(`/api/v1/titles/show/${show}`, {}, list<Season>("seasons"));

export const episodesOf = (show: number, season: number) =>
  ask(
    `/api/v1/titles/show/${show}/season/${season}`,
    {},
    list<Episode>("episodes"),
  );

export const posterUrl = (file: string) =>
  `/api/v1/posters/${encodeURIComponent(file)}`;

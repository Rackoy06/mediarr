// What the owner has and wants. The server decides what each state is.

import { call, CHANGE } from "./session";

const PATIENCE_MS = 30_000;

export type Standing =
  | "have"
  | "downloaded"
  | "downloading"
  | "unknown"
  | "partial"
  | "wanted"
  | "unmonitored";

export interface Held {
  season: number | null;
  episode: number | null;
  state: Standing;
  progress: number | null;
}

export interface Shelved {
  kind: "movie" | "show";
  id: number;
  title: string;
  year: number | null;
  poster: string | null;
  anime: boolean;
  monitored: boolean;
  state: Standing;
  progress: number | null;
  units: Held[];
}

/** The film, season or episode a download is for. */
export interface Target {
  kind: "movie" | "show";
  id: number;
  season?: number;
  episode?: number;
}

export type Reply =
  | { kind: "ok"; titles: Shelved[] }
  | { kind: "ended" }
  | { kind: "problem"; message: string };

const NO_ANSWER = "Mediarr did not answer. Try again.";

async function ask(path: string, init: RequestInit): Promise<Reply> {
  const response = await call(path, init, PATIENCE_MS);
  if (response === null) return { kind: "problem", message: NO_ANSWER };
  if (response.status === 401) return { kind: "ended" };
  const body: unknown = await response.json().catch(() => null);
  const found = body as {
    titles?: unknown;
    error?: { message?: unknown };
  } | null;
  if (response.ok && Array.isArray(found?.titles)) {
    return { kind: "ok", titles: found.titles as Shelved[] };
  }
  const message = found?.error?.message;
  return {
    kind: "problem",
    message: typeof message === "string" ? message : NO_ANSWER,
  };
}

const post = (body: object): RequestInit => ({
  method: "POST",
  headers: { ...CHANGE, "Content-Type": "application/json" },
  body: JSON.stringify(body),
});

export const library = () => ask("/api/v1/library", {});

export const addTitle = (kind: Shelved["kind"], id: number) =>
  ask("/api/v1/library", post({ kind, id }));

export const removeTitle = (kind: Shelved["kind"], id: number) =>
  ask(`/api/v1/library/${kind}/${id}`, { method: "DELETE", headers: CHANGE });

export const setHave = (target: Target, have: boolean) =>
  ask(
    `/api/v1/library/${target.kind}/${target.id}/have`,
    post({ season: target.season, episode: target.episode, have }),
  );

export function words(state: Standing, progress: number | null): string {
  switch (state) {
    case "have":
    case "downloaded":
      return "Downloaded";
    case "downloading":
      return `Downloading ${progress ?? 0}%`;
    case "unknown":
      return "Sent, not seen";
    case "partial":
      return "Partly downloaded";
    case "wanted":
      return "Wanted";
    case "unmonitored":
      return "Not watched";
  }
}

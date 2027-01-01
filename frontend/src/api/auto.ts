// Automatic downloading. The server holds the rules and does the deciding.

import { call, CHANGE } from "./session";

const PATIENCE_MS = 30_000;

export interface Rules {
  enabled: boolean;
  resolutions: number[];
  film_gib: number;
  episode_gib: number;
  min_seeds: number;
}

export interface Auto extends Rules {
  paused: string;
  daily_cap: number;
  sent_today: number;
  client: string | null;
  films_category: string;
  shows_category: string;
  anime_category: string;
  titles: {
    kind: "movie" | "show";
    id: number;
    since: string;
    released: string | null;
  }[];
  sent: {
    kind: "movie" | "show";
    id: number;
    season: number | null;
    episode: number | null;
  }[];
}

export type Reply =
  | { kind: "ok"; auto: Auto }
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
    sent?: unknown;
    error?: { message?: unknown };
  } | null;
  if (
    response.ok &&
    Array.isArray(found?.titles) &&
    Array.isArray(found.sent)
  ) {
    return { kind: "ok", auto: found as unknown as Auto };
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

export const automatic = () => ask("/api/v1/auto", {});

export const saveRules = (rules: Rules) => ask("/api/v1/auto", post(rules));

export const switchTitle = (
  kind: "movie" | "show",
  id: number,
  auto: boolean,
) => ask(`/api/v1/library/${kind}/${id}/auto`, post({ auto }));

export const heights = (resolutions: number[]) =>
  resolutions.map((height) => `${height}p`).join(" or ");

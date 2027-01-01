// The sign-in API. The session cookie is HttpOnly: the browser carries it, and this
// code never reads, stores or logs it, or anything that was typed.

const TIMEOUT_MS = 20_000;
/** Sent with every change, so that another site cannot ask for one with a plain form. */
const CHANGE = { "X-Mediarr-Request": "1" };

export type Session =
  | { kind: "disabled" }
  | { kind: "signed-out" }
  /** A home network server with no account yet. */
  | { kind: "setup-required" }
  | { kind: "signed-in"; username: string }
  | { kind: "wrong-address" }
  | { kind: "unreachable" };

export type SignInResult =
  | { kind: "signed-in"; username: string }
  | { kind: "refused" }
  | { kind: "wait"; seconds: number | null }
  | { kind: "stopped" }
  | { kind: "unavailable" }
  | { kind: "wrong-address" }
  | { kind: "unreachable" };

export type SignOutResult = "signed-out" | "wrong-address" | "failed";

export interface Module {
  id: string;
  name: string;
  status: string;
}

export type Catalog =
  { kind: "list"; modules: Module[] } | { kind: "ended" } | { kind: "failed" };

/** `null` when no answer arrived in time. */
async function call(
  path: string,
  init: RequestInit = {},
): Promise<Response | null> {
  try {
    return await fetch(path, {
      ...init,
      cache: "no-store",
      credentials: "same-origin",
      redirect: "error",
      signal: init.signal
        ? AbortSignal.any([init.signal, AbortSignal.timeout(TIMEOUT_MS)])
        : AbortSignal.timeout(TIMEOUT_MS),
    });
  } catch {
    return null;
  }
}

async function json(response: Response): Promise<unknown> {
  try {
    return await response.json();
  } catch {
    return null;
  }
}

function text(value: unknown, key: string): string | null {
  if (typeof value !== "object" || value === null) return null;
  const found = (value as Record<string, unknown>)[key];
  return typeof found === "string" ? found : null;
}

function errorOf(body: unknown): unknown {
  return typeof body === "object" && body !== null && "error" in body
    ? body.error
    : null;
}

async function errorCode(response: Response): Promise<string | null> {
  return text(errorOf(await json(response)), "code");
}

export async function currentSession(): Promise<Session> {
  const response = await call("/api/v1/session");
  // Without the opt-in the route does not exist.
  if (response?.status === 404) return { kind: "disabled" };
  if (response?.status === 401) {
    return (await errorCode(response)) === "setup_required"
      ? { kind: "setup-required" }
      : { kind: "signed-out" };
  }
  if (response?.status === 403) return { kind: "wrong-address" };
  if (response?.status === 200) {
    const username = text(await json(response), "username");
    if (username !== null) return { kind: "signed-in", username };
  }
  return { kind: "unreachable" };
}

export async function signIn(
  username: string,
  password: string,
): Promise<SignInResult> {
  const response = await call("/api/v1/session", {
    method: "POST",
    headers: { ...CHANGE, "Content-Type": "application/json" },
    body: JSON.stringify({ username, password }),
  });
  switch (response?.status) {
    case 200: {
      const name = text(await json(response), "username");
      return name === null
        ? { kind: "unreachable" }
        : { kind: "signed-in", username: name };
    }
    // Too much to be a password is just as wrong.
    case 400:
    case 401:
      return { kind: "refused" };
    case 403:
      return { kind: "wrong-address" };
    case 429: {
      const body = await json(response);
      const error =
        typeof body === "object" && body !== null && "error" in body
          ? body.error
          : null;
      if (text(error, "code") === "sign_in_stopped") return { kind: "stopped" };
      const seconds = Number(response.headers.get("Retry-After"));
      return {
        kind: "wait",
        seconds: Number.isInteger(seconds) && seconds > 0 ? seconds : null,
      };
    }
    case 503:
      return { kind: "unavailable" };
    default:
      return { kind: "unreachable" };
  }
}

export type CreateResult =
  | { kind: "signed-in"; username: string }
  /** The name or password breaks a rule, which the message states. */
  | { kind: "refused"; message: string }
  | { kind: "wrong-code" }
  | { kind: "expired" }
  | { kind: "exists" }
  | { kind: "wait" }
  | { kind: "unavailable" }
  | { kind: "wrong-address" }
  | { kind: "unreachable" };

/** Makes the first account, and signs it in. */
export async function createAccount(
  code: string,
  username: string,
  password: string,
): Promise<CreateResult> {
  const response = await call("/api/v1/account", {
    method: "POST",
    headers: { ...CHANGE, "Content-Type": "application/json" },
    body: JSON.stringify({ code, username, password }),
  });
  switch (response?.status) {
    case 200: {
      const name = text(await json(response), "username");
      return name === null
        ? { kind: "unreachable" }
        : { kind: "signed-in", username: name };
    }
    case 400: {
      const error = errorOf(await json(response));
      const message = text(error, "message");
      return {
        kind: "refused",
        message:
          text(error, "code") === "account_refused" && message !== null
            ? message
            : "That is too long to be used.",
      };
    }
    case 403: {
      const found = await errorCode(response);
      if (found === "wrong_setup_code") return { kind: "wrong-code" };
      if (found === "setup_code_expired") return { kind: "expired" };
      return { kind: "wrong-address" };
    }
    case 409:
      return { kind: "exists" };
    case 429:
      return { kind: "wait" };
    case 503:
      return { kind: "unavailable" };
    default:
      return { kind: "unreachable" };
  }
}

export async function signOut(): Promise<SignOutResult> {
  const response = await call("/api/v1/session", {
    method: "DELETE",
    headers: CHANGE,
  });
  // A session that has already ended is signed out too.
  if (response?.status === 204 || response?.status === 401) return "signed-out";
  if (response?.status === 403) return "wrong-address";
  return "failed";
}

export interface SetupModule extends Module {
  available: boolean;
  enabled: boolean;
}

export type Setup =
  | { kind: "loaded"; source: "defaults" | "file"; modules: SetupModule[] }
  | { kind: "ended" }
  | { kind: "failed" };

/** What the server read from its settings when it started. */
export async function setupOverview(): Promise<Setup> {
  const response = await call("/api/v1/setup");
  if (response?.status === 401) return { kind: "ended" };
  if (response?.status !== 200) return { kind: "failed" };
  const body = await json(response);
  const source = text(body, "source");
  const list = (body as { modules?: unknown } | null)?.modules;
  if ((source !== "defaults" && source !== "file") || !Array.isArray(list))
    return { kind: "failed" };
  const modules: SetupModule[] = [];
  for (const item of list) {
    const id = text(item, "id");
    const name = text(item, "name");
    const status = text(item, "status");
    const { available, enabled } = (item ?? {}) as Record<string, unknown>;
    if (
      id === null ||
      name === null ||
      status === null ||
      typeof available !== "boolean" ||
      typeof enabled !== "boolean"
    )
      return { kind: "failed" };
    modules.push({ id, name, status, available, enabled });
  }
  return { kind: "loaded", source, modules };
}

export type System =
  | {
      kind: "loaded";
      version: string;
      uptimeSeconds: number;
      schemaVersion: number;
    }
  | { kind: "ended" }
  | { kind: "failed" };

const count = (value: unknown): value is number =>
  typeof value === "number" && Number.isSafeInteger(value) && value >= 0;

export async function systemDetails(): Promise<System> {
  const response = await call("/api/v1/system");
  if (response?.status === 401) return { kind: "ended" };
  if (response?.status !== 200) return { kind: "failed" };
  const body = await json(response);
  const version = text(body, "version");
  const { uptime_seconds: uptime, schema_version: schema } = (body ??
    {}) as Record<string, unknown>;
  if (version === null || !count(uptime) || !count(schema))
    return { kind: "failed" };
  return {
    kind: "loaded",
    version,
    uptimeSeconds: uptime,
    schemaVersion: schema,
  };
}

const STATES = ["not_run", "running", "stopping", "finished"] as const;
const OUTCOMES = [
  "no_problems",
  "problems_found",
  "cancelled",
  "timed_out",
  "could_not_check",
] as const;
const PROBLEMS = ["damaged", "foreign_key", "unrecognised"] as const;

/** The one database check since the server started (ADR-009). */
export interface Check {
  id: string | null;
  state: (typeof STATES)[number];
  outcome: (typeof OUTCOMES)[number] | null;
  problem: (typeof PROBLEMS)[number] | null;
  seconds: number | null;
}

export type CheckReply =
  | { kind: "check"; check: Check }
  | { kind: "ended" }
  /** Another check is running, or the one named is not. */
  | { kind: "conflict" }
  | { kind: "unavailable" }
  | { kind: "failed" };

const CHECK = "/api/v1/diagnostics/database-check";

function oneOf<T extends string>(
  values: readonly T[],
  value: unknown,
): T | null {
  return values.find((known) => known === value) ?? null;
}

/** `null` unless every field agrees with the state. */
function readCheck(body: unknown): Check | null {
  if (typeof body !== "object" || body === null) return null;
  const found = body as Record<string, unknown>;
  const state = oneOf(STATES, found["state"]);
  const outcome = oneOf(OUTCOMES, found["outcome"]);
  const problem = oneOf(PROBLEMS, found["problem"]);
  const { id, seconds } = found;
  const ran = state !== "not_run";
  if (
    state === null ||
    (ran
      ? typeof id !== "string" || !/^[0-9a-f]{16}$/.test(id)
      : id !== null) ||
    (ran ? !count(seconds) : seconds !== null) ||
    (state === "finished" ? outcome === null : found["outcome"] !== null) ||
    (outcome === "problems_found"
      ? problem === null
      : found["problem"] !== null)
  )
    return null;
  return {
    id: id as string | null,
    state,
    outcome,
    problem,
    seconds: seconds as number | null,
  };
}

async function checkReply(
  path: string,
  init: RequestInit,
  expected: number,
): Promise<CheckReply> {
  const response = await call(path, init);
  if (response?.status === 401) return { kind: "ended" };
  if (response?.status === 409) return { kind: "conflict" };
  if (response?.status === 503) return { kind: "unavailable" };
  if (response?.status !== expected) return { kind: "failed" };
  const check = readCheck(await json(response));
  return check === null ? { kind: "failed" } : { kind: "check", check };
}

export const checkState = () => checkReply(CHECK, {}, 200);

export const startCheck = () =>
  checkReply(
    CHECK,
    {
      method: "POST",
      headers: { ...CHANGE, "Content-Type": "application/json" },
      body: "{}",
    },
    202,
  );

export const cancelCheck = (id: string) =>
  checkReply(`${CHECK}/${id}`, { method: "DELETE", headers: CHANGE }, 202);

export interface Release {
  title: string;
  published: number | null;
  /** Bytes, as digits. */
  size: string | null;
  seeders: number | null;
}

export type Found =
  | {
      kind: "found";
      releases: Release[];
      unusable: number;
      truncated: boolean;
    }
  | { kind: "ended" }
  | { kind: "wait"; seconds: number | null }
  | { kind: "busy" | "unreachable" | "timed-out" | "bad" | "invalid" }
  | { kind: "failed" };

function readRelease(item: unknown): Release | null {
  const title = text(item, "title");
  if (title === null) return null;
  const { published, size, seeders } = item as Record<string, unknown>;
  if (
    !(published === null || Number.isSafeInteger(published)) ||
    !(size === null || (typeof size === "string" && /^\d{1,20}$/.test(size))) ||
    !(seeders === null || count(seeders))
  )
    return null;
  return {
    title,
    published: published as number | null,
    size: size,
    seeders: seeders,
  };
}

/** Searches the development test server. Only the text is chosen here. */
export async function searchTestServer(
  query: string,
  signal: AbortSignal,
): Promise<Found> {
  const response = await call("/api/v1/indexers/search", {
    method: "POST",
    headers: { ...CHANGE, "Content-Type": "application/json" },
    body: JSON.stringify({ query }),
    signal,
  });
  switch (response?.status) {
    case 200:
      break;
    case 400:
      return { kind: "invalid" };
    case 401:
      return { kind: "ended" };
    case 409:
      return { kind: "busy" };
    case 429: {
      const seconds = Number(response.headers.get("Retry-After"));
      return {
        kind: "wait",
        seconds: Number.isInteger(seconds) && seconds > 0 ? seconds : null,
      };
    }
    case 502: {
      const body = (await json(response)) as { error?: unknown } | null;
      return text(body?.error, "code") === "search_unreachable"
        ? { kind: "unreachable" }
        : { kind: "bad" };
    }
    case 504:
      return { kind: "timed-out" };
    default:
      return { kind: "failed" };
  }
  const body = (await json(response)) as Record<string, unknown> | null;
  const list = body?.["releases"];
  const unusable = body?.["unusable"];
  const truncated = body?.["truncated"];
  if (
    !Array.isArray(list) ||
    !count(unusable) ||
    typeof truncated !== "boolean"
  )
    return { kind: "failed" };
  const releases: Release[] = [];
  for (const item of list) {
    const release = readRelease(item);
    if (release === null) return { kind: "failed" };
    releases.push(release);
  }
  return { kind: "found", releases, unusable, truncated };
}

export async function moduleCatalog(): Promise<Catalog> {
  const response = await call("/api/v1/modules");
  if (response?.status === 401) return { kind: "ended" };
  if (response?.status !== 200) return { kind: "failed" };
  const body = await json(response);
  if (!Array.isArray(body)) return { kind: "failed" };
  const modules: Module[] = [];
  for (const item of body) {
    const id = text(item, "id");
    const name = text(item, "name");
    const status = text(item, "status");
    if (id === null || name === null || status === null)
      return { kind: "failed" };
    modules.push({ id, name, status });
  }
  return { kind: "list", modules };
}

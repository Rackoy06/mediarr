const TIMEOUT_MS = 10_000;

/** Resolves to true only when the server answers and says it is healthy. */
export async function isHealthy(): Promise<boolean> {
  try {
    const response = await fetch("/api/v1/health", {
      cache: "no-store",
      signal: AbortSignal.timeout(TIMEOUT_MS),
    });
    if (!response.ok) return false;
    const body: unknown = await response.json();
    return (
      typeof body === "object" &&
      body !== null &&
      "status" in body &&
      body.status === "ok"
    );
  } catch {
    // Offline, timed out or not JSON: the server cannot be confirmed as healthy.
    return false;
  }
}

import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import Search from "../src/views/Search.svelte";

const request = vi.fn<typeof fetch>();
const signedOut = vi.fn();
const release = {
  title: "<img src=x> Invented Harbour",
  published: 1_798_711_200,
  size: "1610612736",
  seeders: 4,
};
const found = (over: object = {}) =>
  Response.json({
    releases: [release],
    unusable: 0,
    truncated: false,
    ...over,
  });

beforeEach(() => {
  vi.stubGlobal("fetch", request);
});
afterEach(() => {
  cleanup();
  request.mockReset();
  signedOut.mockReset();
  vi.unstubAllGlobals();
});

const page = () => document.body.textContent ?? "";
const shows = (text: string) => waitFor(() => expect(page()).toContain(text));
const button = (name: string) => screen.getByRole("button", { name });
const box = () => screen.getByLabelText<HTMLInputElement>("Search text");

async function search(text: string) {
  await fireEvent.input(box(), { target: { value: text } });
  await fireEvent.submit(box().closest("form") as HTMLFormElement);
}

const show = () => render(Search, { leaving: false, onsignedout: signedOut });

/** A request that is answered when told to, with the signal it was given. */
function held() {
  const answers: ((response: Response) => void)[] = [];
  const signals: AbortSignal[] = [];
  request.mockImplementation((_, init) => {
    signals.push(init?.signal as AbortSignal);
    return new Promise((resolve) => answers.push(resolve));
  });
  return { answers, signals };
}

describe("test search", () => {
  it("says it is a fixture and asks nothing until told", async () => {
    show();
    expect(page()).toContain("A test fixture only");
    await search("   ");
    expect(request).not.toHaveBeenCalled();
  });

  it("sends only the text and shows the results as text, without links", async () => {
    request.mockResolvedValue(found({ unusable: 2, truncated: true }));
    show();
    await search(" harbour ");
    await shows("1 result.");
    const [path, init] = request.mock.calls[0] ?? [];
    expect(path).toBe("/api/v1/indexers/search");
    expect(init?.method).toBe("POST");
    expect(init?.body).toBe('{"query":"harbour"}');
    expect(page()).toContain("<img src=x> Invented Harbour");
    expect(page()).toContain("1.5 GiB · 2026-12-31 · 4 seeders");
    expect(page()).toContain("left out: 2.");
    expect(page()).toContain("more than is shown");
    expect(document.querySelectorAll("img, a")).toHaveLength(0);
  });

  it("runs one search at a time and ignores a cancelled answer", async () => {
    const { answers, signals } = held();
    show();
    await search("first");
    await search("again");
    expect(request).toHaveBeenCalledTimes(1);
    await fireEvent.click(button("Cancel"));
    expect(signals[0]?.aborted).toBe(true);
    await search("second");
    answers[0]?.(found());
    answers[1]?.(found({ releases: [] }));
    await shows("0 results.");
    expect(page()).not.toContain("Invented Harbour");
  });

  it("abandons the search when it is taken off the page", async () => {
    const { signals } = held();
    const view = show();
    await search("a");
    view.unmount();
    expect(signals[0]?.aborted).toBe(true);
  });

  const code = (status: number, name: string, headers = {}) =>
    Response.json(
      { error: { code: name, message: "<b>server</b>" } },
      { status, headers },
    );

  it.each([
    [code(409, "search_busy"), "Another search has not ended"],
    [code(429, "search_waiting", { "Retry-After": "30" }), "Wait 30 seconds"],
    [code(502, "search_unreachable"), "could not be reached"],
    [code(502, "search_failed"), "something unreadable"],
    [code(504, "search_timed_out"), "took too long"],
    [code(400, "invalid_request"), "without line breaks"],
    [code(404, "not_found"), "did not reach Mediarr"],
    [found({ releases: [{ title: 1 }] }), "did not reach Mediarr"],
  ])("explains a failure in its own words (%#)", async (reply, words) => {
    request.mockResolvedValue(reply);
    show();
    await search("a");
    await shows(words);
    expect(page()).not.toContain("server</b>");
  });

  it("goes back to sign-in when the session has ended", async () => {
    request.mockResolvedValue(code(401, "unauthorized"));
    show();
    await search("a");
    await waitFor(() => expect(signedOut).toHaveBeenCalledOnce());
  });
});

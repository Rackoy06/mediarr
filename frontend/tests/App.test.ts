import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "../src/App.svelte";

type Reply = () => Response | Promise<Response>;

const request = vi.fn<typeof fetch>();
/** Queued answers by method and path; the last one repeats. */
let replies: Record<string, Reply[]> = {};

const json =
  (status: number, body: unknown, headers: Record<string, string> = {}) =>
  () =>
    Response.json(body, { status, headers });
const offline = () => Promise.reject(new TypeError("offline"));
const error = (code: string) => ({ error: { code, message: "<b>server</b>" } });
const account = json(200, { username: "sam", role: "admin" });
const signedOut = json(401, error("unauthorized"));
const noRoute = json(404, error("not_found"));
const healthy = json(200, { status: "ok" });
const catalog = json(200, [
  { id: "movies", name: "Movies", status: "planned", available: false },
  { id: "odd", name: "<img src=x>", status: "planned", available: false },
]);

const overview = (source: string, over: object = {}) =>
  json(200, {
    source,
    modules: [
      {
        id: "movies",
        name: "Movies",
        status: "planned",
        available: false,
        enabled: false,
        ...over,
      },
    ],
  });

const details = (uptime: unknown, over: object = {}) =>
  json(200, {
    version: "0.0.0",
    uptime_seconds: uptime,
    schema_version: 2,
    ...over,
  });

const ID = "00000000000000ab";
const checked = (
  state: string,
  outcome: string | null = null,
  problem: string | null = null,
  status = state === "not_run" ? 200 : 202,
) =>
  json(status, {
    id: state === "not_run" ? null : ID,
    state,
    outcome,
    problem,
    seconds: state === "not_run" ? null : 1,
  });

const auto = (over: object = {}) =>
  json(200, {
    enabled: false,
    paused: "",
    resolutions: [1080, 720],
    film_gib: 15,
    episode_gib: 4,
    min_seeds: 3,
    daily_cap: 10,
    sent_today: 0,
    client: "http://qbit:8080",
    films_category: "films",
    shows_category: "",
    anime_category: "",
    titles: [],
    sent: [],
    ...over,
  });

beforeEach(() => {
  at("http://mediarr.localhost:8967/");
  replies = {
    "GET /api/v1/setup": [overview("defaults")],
    "GET /api/v1/prowlarr": [json(200, { url: null })],
    "GET /api/v1/metadata": [json(200, { configured: false })],
    "GET /api/v1/downloader": [
      json(200, { url: null, films: "", shows: "", anime: "" }),
    ],
    "GET /api/v1/system": [details(5)],
    "GET /api/v1/auto": [auto()],
    "GET /api/v1/diagnostics/database-check": [checked("not_run")],
  };
  request.mockImplementation(async (path, init) => {
    const key = `${init?.method ?? "GET"} ${String(path)}`;
    const queue = replies[key] ?? [];
    const reply = queue.length > 1 ? queue.shift() : queue[0];
    if (!reply) throw new Error(`no reply for ${key}`);
    return reply();
  });
  vi.stubGlobal("fetch", request);
});
afterEach(() => {
  cleanup();
  request.mockReset();
  vi.unstubAllGlobals();
});

/** Where the page was loaded from, which decides what it says. */
const at = (url: string) =>
  (
    window as unknown as { happyDOM: { setURL: (url: string) => void } }
  ).happyDOM.setURL(url);
const page = () => (document.body.textContent ?? "").replace(/\s+/g, " ");
const shows = (text: string) => waitFor(() => expect(page()).toContain(text));
const button = (name: string | RegExp) => screen.getByRole("button", { name });
const field = (label: string) =>
  screen.getByLabelText<HTMLInputElement>(label, { selector: "input" });
const calls = () =>
  request.mock.calls.map(
    ([path, init]) => `${init?.method ?? "GET"} ${String(path)}`,
  );

/** The signed-in pages are all loaded; only the chosen one can be used. */
const visit = async (name: string) =>
  fireEvent.click(await screen.findByRole("button", { name }));

async function enter(password = "zebra-quilt-canary-7391") {
  await fireEvent.input(field("User name"), { target: { value: "sam" } });
  await fireEvent.input(field("Password"), { target: { value: password } });
  await fireEvent.submit(field("Password").closest("form") as HTMLFormElement);
}

async function form() {
  replies["GET /api/v1/session"] = [signedOut];
  render(App);
  await shows("For development on this computer only.");
}

describe("without the sign-in routes", () => {
  beforeEach(() => (replies["GET /api/v1/session"] = [noRoute]));

  it("shows the status page as before", async () => {
    replies["GET /api/v1/health"] = [healthy];
    render(App);
    await shows("Mediarr is running");
    expect(screen.queryByLabelText("Password")).toBeNull();
  });

  it.each([
    ["the network fails", offline],
    ["the server errors", json(503, {})],
    ["the reply is HTML", () => new Response("<html></html>")],
    ["the status is unknown", json(200, { status: "?" })],
    ["the reply is null", json(200, null)],
  ])("reports an unreachable server when %s", async (_, reply) => {
    replies["GET /api/v1/health"] = [reply];
    render(App);
    await shows("Can’t reach Mediarr");
  });

  it("checks again, keeping focus and ignoring repeated clicks", async () => {
    let respond: (response: Response) => void = () => undefined;
    replies["GET /api/v1/health"] = [
      offline,
      () => new Promise((resolve) => (respond = resolve)),
    ];
    render(App);
    await shows("Can’t reach Mediarr");
    button("Check again").focus();
    await fireEvent.click(button("Check again"));
    await fireEvent.click(button("Check again"));
    expect(button("Check again").getAttribute("aria-disabled")).toBe("true");
    expect(calls().filter((call) => call.endsWith("health"))).toHaveLength(2);
    respond(Response.json({ status: "ok" }));
    await shows("Mediarr is running");
    expect(document.activeElement).toBe(button("Check again"));
  });
});

describe("opening the page with sign-in on", () => {
  it("offers to check again when the server cannot be reached", async () => {
    replies["GET /api/v1/session"] = [offline, signedOut];
    render(App);
    await shows("Can’t reach Mediarr");
    await fireEvent.click(button("Check again"));
    await shows("For development on this computer only.");
  });

  it("names the only address that works", async () => {
    replies["GET /api/v1/session"] = [json(403, error("request_refused"))];
    render(App);
    await shows("Sign-in works only at");
    const [link] = screen.getAllByRole<HTMLAnchorElement>("link");
    expect(link?.href).toMatch(/^http:\/\/mediarr\.localhost(:\d+)?\/$/);
    expect(screen.queryByLabelText("Password")).toBeNull();
  });

  it("shows the catalog at once when already signed in, as after a reload", async () => {
    replies["GET /api/v1/session"] = [account];
    replies["GET /api/v1/modules"] = [catalog];
    render(App);
    await shows("Signed in as sam");
    await shows("Movies");
    // Server text stays text.
    expect(page()).toContain("<img src=x>");
    expect(document.querySelector("img")).toBeNull();
    expect(document.activeElement?.tagName).toBe("H2");
  });
});

describe("signing in", () => {
  it("sends one same-origin JSON request and forgets the password at once", async () => {
    await form();
    let respond: (response: Response) => void = () => undefined;
    replies["POST /api/v1/session"] = [
      () => new Promise((resolve) => (respond = resolve)),
    ];
    replies["GET /api/v1/modules"] = [catalog];
    await enter();
    expect(field("Password").value).toBe("");
    expect(field("Password").readOnly).toBe(true);
    await fireEvent.submit(
      field("Password").closest("form") as HTMLFormElement,
    );
    const posts = request.mock.calls.filter(([, i]) => i?.method === "POST");
    expect(posts).toHaveLength(1);
    const init = posts[0]?.[1];
    expect(init?.credentials).toBe("same-origin");
    expect(init?.redirect).toBe("error");
    expect(init?.headers).toEqual({
      "X-Mediarr-Request": "1",
      "Content-Type": "application/json",
    });
    expect(init?.body).toBe(
      '{"username":"sam","password":"zebra-quilt-canary-7391","remember":false}',
    );
    respond(Response.json({ username: "sam", role: "admin" }));
    await shows("Signed in as sam");
    expect(page()).not.toContain("canary");
    expect(localStorage.length + sessionStorage.length).toBe(0);
  });

  it("cannot be sent by the browser itself", async () => {
    await form();
    const element = field("Password").closest("form") as HTMLFormElement;
    expect(element.getAttribute("action")).toBeNull();
    expect([...element.querySelectorAll("input[name]")]).toHaveLength(0);
    const event = new Event("submit", { bubbles: true, cancelable: true });
    replies["POST /api/v1/session"] = [signedOut];
    element.dispatchEvent(event);
    expect(event.defaultPrevented).toBe(true);
    expect(field("Password").getAttribute("maxlength")).toBeNull();
  });

  it.each([
    [json(401, error("invalid_credentials")), "may no longer be used"],
    [json(400, error("invalid_request")), "may no longer be used"],
    [
      json(429, error("too_many_attempts"), { "Retry-After": "8" }),
      "Wait 8 seconds",
    ],
    [
      json(429, error("too_many_attempts"), { "Retry-After": "1" }),
      "Wait 1 second,",
    ],
    [json(429, error("sign_in_stopped")), "until Mediarr is restarted"],
    [json(503, error("sign_in_unavailable")), "server’s log"],
    [json(500, {}), "did not answer"],
    [offline, "did not answer"],
  ])("explains a refusal and clears the password", async (reply, message) => {
    await form();
    replies["POST /api/v1/session"] = [reply];
    await enter();
    await shows(message);
    expect(screen.getByRole("alert").textContent).toContain(message);
    expect(field("Password").value).toBe("");
    expect(field("Password").readOnly).toBe(false);
    expect(field("User name").value).toBe("sam");
    await waitFor(() => expect(document.activeElement).toBe(field("Password")));
    expect(page()).not.toContain("server</b>");
    expect(page()).not.toContain("canary");
  });

  it("points to the right address when the server refuses this one", async () => {
    await form();
    replies["POST /api/v1/session"] = [json(403, error("request_refused"))];
    await enter();
    await shows("Sign-in works only at");
  });
});

describe("signed in", () => {
  async function signedIn() {
    replies["GET /api/v1/session"] = [account];
    replies["GET /api/v1/modules"] = [catalog];
    render(App);
    await shows("Movies");
  }

  it.each([[() => new Response(null, { status: 204 })], [signedOut]])(
    "signs out",
    async (reply) => {
      await signedIn();
      replies["DELETE /api/v1/session"] = [reply];
      await fireEvent.click(button("Sign out"));
      await shows("You are signed out.");
      const init = request.mock.calls.at(-1)?.[1];
      expect(init?.headers).toEqual({ "X-Mediarr-Request": "1" });
      expect(page()).not.toContain("Movies");
    },
  );

  it("does not claim to be signed out when the server did not answer", async () => {
    await signedIn();
    replies["DELETE /api/v1/session"] = [offline];
    await fireEvent.click(button("Sign out"));
    await shows("you may still be signed in");
    expect(page()).toContain("Signed in as sam");
  });

  /** A reload of the list whose answer arrives when the test says. */
  async function slowReload() {
    await signedIn();
    await visit("System");
    let respond: (response: Response) => void = () => undefined;
    replies["GET /api/v1/modules"] = [
      () => new Promise((resolve) => (respond = resolve)),
    ];
    await fireEvent.click(button("Reload list"));
    return (response: Response) => respond(response);
  }
  const settle = () => new Promise((resolve) => setTimeout(resolve, 20));
  const ended = () => Response.json(error("unauthorized"), { status: 401 });

  it("is not told the session ended by an answer that follows sign-out", async () => {
    const answer = await slowReload();
    replies["DELETE /api/v1/session"] = [
      () => new Response(null, { status: 204 }),
    ];
    await fireEvent.click(button("Sign out"));
    await shows("You are signed out.");
    answer(ended());
    await settle();
    expect(page()).toContain("You are signed out.");
    expect(page()).not.toContain("Your session has ended.");
  });

  it("ignores a list answer that arrives while signing out", async () => {
    const answer = await slowReload();
    let leave: (response: Response) => void = () => undefined;
    replies["DELETE /api/v1/session"] = [
      () => new Promise((resolve) => (leave = resolve)),
    ];
    await fireEvent.click(button("Sign out"));
    expect(button("Reload list").getAttribute("aria-disabled")).toBe("true");
    answer(ended());
    await settle();
    expect(page()).toContain("Signed in as sam");
    leave(new Response(null, { status: 204 }));
    await shows("You are signed out.");
  });

  it("is not thrown out of a new session by the old view's answer", async () => {
    const answer = await slowReload();
    replies["DELETE /api/v1/session"] = [
      () => new Response(null, { status: 204 }),
    ];
    await fireEvent.click(button("Sign out"));
    await shows("You are signed out.");
    replies["POST /api/v1/session"] = [account];
    replies["GET /api/v1/modules"] = [catalog];
    await enter();
    await shows("Movies");
    answer(ended());
    await settle();
    expect(page()).toContain("Signed in as sam");
  });

  it("returns to the form when the session has ended", async () => {
    await signedIn();
    await visit("System");
    replies["GET /api/v1/modules"] = [signedOut];
    await fireEvent.click(button("Reload list"));
    await shows("Your session has ended.");
    expect(page()).not.toContain("Movies");
    expect(document.activeElement?.textContent).toBe("Sign in");
  });

  it.each([offline, json(500, {}), json(200, [{ id: 1 }])])(
    "says when the list cannot be loaded",
    async (reply) => {
      replies["GET /api/v1/session"] = [account];
      replies["GET /api/v1/modules"] = [reply];
      render(App);
      await shows("could not be loaded");
    },
  );
});

describe("setup overview", () => {
  const signedIn = () => {
    replies["GET /api/v1/session"] = [account];
    replies["GET /api/v1/modules"] = [catalog];
  };
  const region = () => screen.getByRole("region", { name: "Setup" });
  const requests = () =>
    calls().filter((call) => call === "GET /api/v1/setup").length;

  it("describes the defaults and offers nothing to change", async () => {
    signedIn();
    render(App);
    await visit("System");
    await shows("there was no settings.json");
    expect(region().textContent).toContain("None yet.");
    expect(region().textContent).toContain("mediarr config check");
    expect(region().textContent).toContain("restart Mediarr");
    expect(
      region().querySelectorAll("input, select, button, progress, a"),
    ).toHaveLength(0);
    expect(requests()).toBe(1);
  });

  it("says when a file was read and names what it enabled", async () => {
    signedIn();
    replies["GET /api/v1/setup"] = [
      overview("file", { enabled: true, available: true }),
    ];
    render(App);
    await visit("System");
    await shows("Read from settings.json");
    expect(region().textContent).toContain("Movies");
    expect(region().textContent).toContain("1 of 1.");
  });

  it.each([
    ["the network fails", offline],
    ["the server errors", json(503, {})],
    ["the source is unknown", overview("memory")],
    ["a flag is not a boolean", overview("file", { enabled: "no" })],
    ["the reply is null", json(200, null)],
  ])("can be asked again when %s", async (_, reply) => {
    signedIn();
    replies["GET /api/v1/setup"] = [reply, overview("defaults")];
    render(App);
    await visit("System");
    await shows("The setup could not be loaded.");
    await shows("Movies");
    await fireEvent.click(button("Load setup"));
    await shows("there was no settings.json");
    expect(page()).not.toContain("could not be loaded");
  });

  it("returns to the form when the session has ended", async () => {
    signedIn();
    replies["GET /api/v1/setup"] = [signedOut];
    render(App);
    await visit("System");
    await shows("Your session has ended.");
  });

  it("drops an answer that arrives after sign-out", async () => {
    signedIn();
    let respond: (response: Response) => void = () => undefined;
    replies["GET /api/v1/setup"] = [
      () => new Promise((resolve) => (respond = resolve)),
    ];
    replies["DELETE /api/v1/session"] = [
      () => new Response(null, { status: 204 }),
    ];
    render(App);
    await visit("System");
    await shows("Loading the setup…");
    await fireEvent.click(button("Sign out"));
    await shows("You are signed out.");
    respond(Response.json({ error: {} }, { status: 401 }));
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(page()).toContain("You are signed out.");
    expect(page()).not.toContain("Your session has ended.");
  });

  it("can be loaded after a sign-out that failed while it was loading", async () => {
    signedIn();
    let respond: (response: Response) => void = () => undefined;
    let leave: (response: Response) => void = () => undefined;
    replies["GET /api/v1/setup"] = [
      () => new Promise((resolve) => (respond = resolve)),
      overview("defaults"),
    ];
    replies["DELETE /api/v1/session"] = [
      () => new Promise((resolve) => (leave = resolve)),
    ];
    render(App);
    await visit("System");
    await shows("Loading the setup…");
    await fireEvent.click(button("Sign out"));
    respond(Response.json({}, { status: 401 }));
    await shows("Load setup");
    leave(new Response(null, { status: 503 }));
    await shows("Sign-out did not reach Mediarr");
    await fireEvent.click(button("Load setup"));
    await shows("there was no settings.json");
  });
});

describe("test search", () => {
  beforeEach(() => {
    replies["GET /api/v1/session"] = [account];
    replies["GET /api/v1/modules"] = [catalog];
  });

  it.each([
    [{ status: "planned", enabled: false }, false],
    [{ status: "test_fixture", available: true, enabled: false }, false],
    [{ status: "test_fixture", available: true, enabled: true }, true],
  ])("is offered only when the server says it is on (%#)", async (over, on) => {
    replies["GET /api/v1/setup"] = [overview("file", over)];
    render(App);
    await visit("Releases");
    await shows("Read from settings.json");
    expect(screen.queryByLabelText("Search text") !== null).toBe(on);
    expect(calls()).not.toContain("POST /api/v1/indexers/search");
  });
});

describe("system details", () => {
  const signedIn = () => {
    replies["GET /api/v1/session"] = [account];
    replies["GET /api/v1/modules"] = [catalog];
  };
  const region = () => screen.getByRole("region", { name: "System" });
  const refresh = () => button("Refresh system details");
  const requests = () =>
    calls().filter((call) => call === "GET /api/v1/system").length;
  const says = (text: string) =>
    waitFor(() => expect(region().textContent).toContain(text));

  it.each([
    [0, "0 seconds"],
    [1, "1 second"],
    [59, "59 seconds"],
    [60, "1 minute"],
    [3_600, "1 hour, 0 minutes"],
    [3_725, "1 hour, 2 minutes"],
    [90_061, "1 day, 1 hour, 1 minute"],
    [172_800, "2 days, 0 hours, 0 minutes"],
  ])("writes %i seconds as %s", async (seconds, text) => {
    signedIn();
    replies["GET /api/v1/system"] = [details(seconds)];
    render(App);
    await visit("System");
    await says(text);
    expect(region().textContent).toContain("0.0.0");
    expect(region().textContent).toContain("Database schema at start");
  });

  it("asks again only when told to, once at a time", async () => {
    signedIn();
    let respond: (response: Response) => void = () => undefined;
    replies["GET /api/v1/system"] = [
      details(5),
      () => new Promise((resolve) => (respond = resolve)),
    ];
    render(App);
    await visit("System");
    await says("5 seconds");
    expect(requests()).toBe(1);
    refresh().focus();
    await fireEvent.click(refresh());
    await fireEvent.click(refresh());
    expect(refresh().getAttribute("aria-disabled")).toBe("true");
    expect(region().textContent).toContain("5 seconds");
    expect(requests()).toBe(2);
    respond(await details(120)());
    await says("2 minutes");
    expect(document.activeElement).toBe(refresh());
  });

  it.each([
    ["the network fails", offline],
    ["the server errors", json(503, {})],
    ["the uptime is negative", details(-1)],
    ["the uptime is a fraction", details(1.5)],
    ["the uptime is text", details("5")],
    ["the schema is missing", details(5, { schema_version: undefined })],
    ["the reply is null", json(200, null)],
  ])("drops the old reading when %s", async (_, reply) => {
    signedIn();
    replies["GET /api/v1/system"] = [details(5), reply, details(60)];
    render(App);
    await visit("System");
    await says("5 seconds");
    await fireEvent.click(refresh());
    await says("could not be loaded");
    expect(region().textContent).not.toContain("5 seconds");
    await fireEvent.click(refresh());
    await says("1 minute");
    expect(region().textContent).not.toContain("could not be loaded");
  });

  it("returns to the form when the session has ended", async () => {
    signedIn();
    replies["GET /api/v1/system"] = [details(5), signedOut];
    render(App);
    await visit("System");
    await says("5 seconds");
    await fireEvent.click(refresh());
    await shows("Your session has ended.");
  });

  it("drops an answer that arrives after sign-out", async () => {
    signedIn();
    let respond: (response: Response) => void = () => undefined;
    replies["GET /api/v1/system"] = [
      () => new Promise((resolve) => (respond = resolve)),
    ];
    replies["DELETE /api/v1/session"] = [
      () => new Response(null, { status: 204 }),
    ];
    render(App);
    await visit("System");
    await shows("Loading the system details…");
    await fireEvent.click(button("Sign out"));
    await shows("You are signed out.");
    respond(Response.json({}, { status: 401 }));
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(page()).not.toContain("Your session has ended.");
  });
});

describe("database check", () => {
  const PATH = "/api/v1/diagnostics/database-check";
  const read = (state: string, outcome?: string, problem?: string) =>
    checked(state, outcome, problem, 200);
  const asked = (method: string) =>
    calls().filter((call) => call.startsWith(`${method} ${PATH}`)).length;
  const tick = async (ms = 0) => {
    for (let turn = 0; turn < 5; turn++) await vi.advanceTimersByTimeAsync(0);
    await vi.advanceTimersByTimeAsync(ms);
    for (let turn = 0; turn < 5; turn++) await vi.advanceTimersByTimeAsync(0);
  };
  const disabled = (name: string) =>
    button(name).getAttribute("aria-disabled") === "true";
  const click = async (name: string) => {
    await fireEvent.click(button(name));
    await tick();
  };

  async function open(...states: Reply[]) {
    replies["GET /api/v1/session"] = [account];
    replies["GET /api/v1/modules"] = [catalog];
    if (states.length) replies[`GET ${PATH}`] = states;
    const view = render(App);
    await tick();
    await fireEvent.click(button("System"));
    await tick();
    return view;
  }

  beforeEach(() => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it("reads once and neither starts nor polls by itself", async () => {
    await open();
    await tick(10_000);
    expect(page()).toContain("No check has run since Mediarr started.");
    expect(asked("GET")).toBe(1);
    expect(asked("POST")).toBe(0);
    expect(disabled("Cancel check")).toBe(true);
    await click("Cancel check");
    expect(asked("DELETE")).toBe(0);
  });

  it("starts on a click, polls until finished and then stops", async () => {
    replies[`POST ${PATH}`] = [checked("running")];
    await open(
      read("not_run"),
      read("running"),
      read("finished", "no_problems"),
    );
    button("Check database").focus();
    await fireEvent.click(button("Check database"));
    await fireEvent.click(button("Check database"));
    await tick();
    expect(asked("POST")).toBe(1);
    expect(page()).toContain("Checking the database…");
    await tick(999);
    expect(asked("GET")).toBe(1);
    await tick(1);
    expect(asked("GET")).toBe(2);
    await tick(1000);
    expect(page()).toContain("No problems found.");
    expect(page()).toContain("does not prove");
    await tick(60_000);
    expect(asked("GET")).toBe(3);
    expect(asked("POST")).toBe(1);
    expect(document.activeElement).toBe(button("Check database"));
  });

  it.each([
    ["problems_found", "damaged", "found damage"],
    ["problems_found", "foreign_key", "records that are missing"],
    ["problems_found", "unrecognised", "not laid out"],
    ["cancelled", undefined, "was cancelled"],
    ["timed_out", undefined, "took too long"],
    ["could_not_check", undefined, "could not be checked"],
  ])("explains %s %s", async (outcome, problem, text) => {
    await open(read("finished", outcome, problem));
    expect(page()).toContain(text);
    expect(page()).not.toContain("No problems found.");
    expect(disabled("Check database")).toBe(false);
  });

  it("cancels the running check by its ID and shows that it is stopping", async () => {
    replies[`DELETE ${PATH}/${ID}`] = [checked("stopping")];
    await open(read("running"), read("finished", "cancelled"));
    button("Cancel check").focus();
    await click("Cancel check");
    expect(asked("DELETE")).toBe(1);
    expect(page()).toContain("Stopping. The check has not ended yet.");
    expect(disabled("Cancel check")).toBe(true);
    expect(disabled("Check database")).toBe(true);
    await tick(1000);
    expect(page()).toContain("The check was cancelled.");
    expect(document.activeElement).toBe(button("Cancel check"));
  });

  it("sends a cancel only after a poll that is on its way", async () => {
    let respond: (response: Response) => void = () => undefined;
    replies[`DELETE ${PATH}/${ID}`] = [checked("stopping")];
    await open(
      read("running"),
      () => new Promise((resolve) => (respond = resolve)),
      read("stopping"),
    );
    await tick(1000);
    expect(asked("GET")).toBe(2);
    await tick(10_000);
    expect(asked("GET")).toBe(2);
    await click("Cancel check");
    expect(asked("DELETE")).toBe(0);
    respond(await read("running")());
    await tick();
    expect(asked("DELETE")).toBe(1);
    expect(page()).toContain("Stopping.");
  });

  it.each([
    ["start", `POST ${PATH}`, "not_run", "Check database", "already running"],
    ["cancel", `DELETE ${PATH}/${ID}`, "running", "Cancel check", "no longer"],
  ])(
    "reads the state again after a %s conflict",
    async (_, key, state, name, text) => {
      replies[key] = [json(409, error("conflict"))];
      await open(read(state), read("finished", "no_problems"));
      await click(name);
      expect(page()).toContain(text);
      expect(page()).toContain("No problems found.");
      expect(asked("GET")).toBe(2);
    },
  );

  it.each([
    ["the network fails", offline, "did not confirm"],
    ["the server cannot", json(503, error("x")), "cannot be started now"],
  ])("does not try again by itself when %s", async (_, reply, text) => {
    replies[`POST ${PATH}`] = [reply];
    await open();
    await click("Check database");
    await tick(10_000);
    expect(page()).toContain(text);
    expect(asked("POST")).toBe(1);
  });

  it.each([
    ["the network fails", offline],
    ["the server errors", json(500, {})],
    ["the state is unknown", read("paused")],
    ["a finished check has no outcome", read("finished")],
    ["a running check has an outcome", read("running", "no_problems")],
    ["the ID is not one", json(200, { id: "../x", state: "running" })],
  ])("stops polling and offers a refresh when %s", async (_, reply) => {
    await open(read("running"), reply, read("finished", "no_problems"));
    await tick(1000);
    expect(page()).toContain("status could not be loaded");
    expect(page()).not.toContain("Checking the database…");
    await tick(10_000);
    expect(asked("GET")).toBe(2);
    await click("Refresh check status");
    expect(page()).toContain("No problems found.");
    expect(page()).not.toContain("could not be loaded");
  });

  it("gives up polling after a minute and says so", async () => {
    await open(read("stopping"));
    await tick();
    for (let second = 0; second < 90; second++) await tick(1000);
    expect(asked("GET")).toBe(61);
    expect(page()).toContain("Still not finished.");
  });

  it("returns to the form when the session has ended, as after a restart", async () => {
    await open(read("running"), signedOut);
    await tick(1000);
    expect(page()).toContain("Your session has ended.");
    await tick(10_000);
    expect(asked("GET")).toBe(2);
    expect(asked("POST")).toBe(0);
  });

  it("asks nothing more once signed out, and drops a late answer", async () => {
    let respond: (response: Response) => void = () => undefined;
    replies["DELETE /api/v1/session"] = [
      () => new Response(null, { status: 204 }),
    ];
    await open(
      read("running"),
      () => new Promise((resolve) => (respond = resolve)),
    );
    await tick(1000);
    await click("Sign out");
    expect(page()).toContain("You are signed out.");
    respond(Response.json({}, { status: 401 }));
    await tick(10_000);
    expect(page()).not.toContain("Your session has ended.");
    expect(asked("GET")).toBe(2);
  });

  it("stops polling when the view is closed", async () => {
    const view = await open(read("running"));
    view.unmount();
    await tick(10_000);
    expect(asked("GET")).toBe(1);
  });

  it("carries on polling when signing out fails", async () => {
    let leave: (response: Response) => void = () => undefined;
    replies["DELETE /api/v1/session"] = [
      () => new Promise((resolve) => (leave = resolve)),
    ];
    await open(read("running"), read("finished", "no_problems"));
    await click("Sign out");
    await tick(5000);
    expect(asked("GET")).toBe(1);
    leave(new Response(null, { status: 503 }));
    await tick(1000);
    expect(page()).toContain("No problems found.");
  });
});

describe("on a home network", () => {
  const PASSWORD = "walnut-ferry-canary-4826";

  beforeEach(() => at("http://192.168.1.10:8967/"));

  async function setup(replies_: Reply[]) {
    replies["GET /api/v1/session"] = [json(401, error("setup_required"))];
    replies["POST /api/v1/account"] = replies_;
    render(App);
    await shows("Create your account");
  }

  async function fill(repeated = PASSWORD) {
    for (const [label, value] of [
      ["User name", "sam"],
      ["Password", PASSWORD],
      ["Password again", repeated],
    ] as const)
      await fireEvent.input(field(label), { target: { value } });
    await fireEvent.submit(
      field("Password").closest("form") as HTMLFormElement,
    );
  }

  it("says that the sign-in page is not encrypted", async () => {
    replies["GET /api/v1/session"] = [signedOut];
    render(App);
    await shows("this page is not encrypted");
    expect(page()).not.toContain("For development");
  });

  it("makes the first account and signs it in", async () => {
    await setup([account]);
    expect(page()).toContain("This page is not encrypted");
    await fill();
    await shows("Signed in as sam");
    const sent = request.mock.calls.find(
      ([path]) => String(path) === "/api/v1/account",
    );
    expect(JSON.parse(sent?.[1]?.body as string)).toEqual({
      username: "sam",
      password: PASSWORD,
      remember: false,
    });
    expect(localStorage.length + sessionStorage.length).toBe(0);
  });

  it("sends nothing when the passwords differ", async () => {
    await setup([account]);
    await fill("walnut-ferry-canary-4827");
    await shows("The two passwords are not the same.");
    expect(calls()).not.toContain("POST /api/v1/account");
  });

  it.each([
    [json(429, error("too_many_attempts")), "Try again."],
    [json(503, error("sign_in_unavailable")), "Check Mediarr’s log."],
    [json(400, error("account_refused")), "<b>server</b>"],
    [json(400, error("invalid_request")), "too long"],
    [offline, "did not answer"],
  ])("keeps the form and says why %#", async (reply, words) => {
    await setup([reply]);
    await fill();
    await shows(words);
    // The rule is shown as text, never as markup.
    expect(document.querySelector("b")).toBeNull();
    expect(field("User name").value).toBe("sam");
  });

  it("goes to the sign-in form when there is already an account", async () => {
    await setup([json(409, error("already_set_up"))]);
    await fill();
    await shows("There is already an account. Sign in with it.");
    expect(field("Password").value).toBe("");
  });
});

describe("Prowlarr", () => {
  const KEY = "0123456789abcdef";
  const URL_ = "http://prowlarr:9696";

  beforeEach(() => (replies["GET /api/v1/session"] = [account]));

  const type = (label: string, value: string) =>
    fireEvent.input(screen.getByLabelText(label), { target: { value } });
  const send = (label: string) =>
    fireEvent.submit(
      screen.getByLabelText(label).closest("form") as HTMLFormElement,
    );
  const sent = (key: string) =>
    request.mock.calls.find(
      ([path, init]) => `${init?.method ?? "GET"} ${String(path)}` === key,
    )?.[1]?.body;

  it("connects, keeping no copy of the key", async () => {
    replies["POST /api/v1/prowlarr"] = [
      json(502, { error: { code: "prowlarr_refused", message: "Wrong key." } }),
      json(200, { url: URL_, version: "2" }),
    ];
    render(App);
    await visit("Releases");
    await waitFor(() => screen.getByLabelText("API key"));
    await type("API key", KEY);
    await send("API key");
    await waitFor(() => screen.getByText("Wrong key."));
    await send("API key");
    await waitFor(() => screen.getByLabelText("Film or show"));
    expect(JSON.parse(sent("POST /api/v1/prowlarr") as string)).toEqual({
      url: URL_,
      api_key: KEY,
    });
    expect(document.body.innerHTML).not.toContain(KEY);
    expect(localStorage.length + sessionStorage.length).toBe(0);
  });

  it("searches and shows what was found as text", async () => {
    replies["GET /api/v1/prowlarr"] = [json(200, { url: URL_ })];
    replies["POST /api/v1/search"] = [
      json(200, {
        releases: [
          {
            title: "<img src=x>",
            indexer: "Mine",
            size: "2147483648",
            seeders: 7,
            age_days: 3,
          },
        ],
      }),
    ];
    render(App);
    await visit("Releases");
    await waitFor(() => screen.getByLabelText("Film or show"));
    await type("Film or show", "bunny");
    await send("Film or show");
    await waitFor(() => screen.getByText("1 result."));
    screen.getByText("<img src=x>");
    for (const said of ["Mine", "2.0 GiB", "7", "3 days"]) {
      expect(page()).toContain(said);
    }
    expect(document.querySelector("img")).toBeNull();
  });
});

describe("titles", () => {
  const release = {
    title: "Show S01E02 1080p",
    indexer: "Mine",
    size: "1024",
    seeders: 3,
    leechers: 1,
    age_days: 1,
    id: null,
  };
  const title = (kind: string, id: number, anime = false) => ({
    kind,
    id,
    title: "Same <b>Name</b>",
    year: 1999,
    overview: "About it.",
    poster: kind === "movie" ? "abc123.jpg" : null,
    anime,
  });

  beforeEach(() => (replies["GET /api/v1/session"] = [account]));

  it("asks for the token before anything, and forgets it once saved", async () => {
    replies["POST /api/v1/metadata"] = [json(200, { configured: true })];
    render(App);
    const label = "TMDB API Read Access Token";
    const input = (await screen.findByLabelText(label)) as HTMLInputElement;
    await fireEvent.input(input, { target: { value: "secret-token" } });
    await fireEvent.submit(input.closest("form") as HTMLFormElement);
    await screen.findByLabelText("Title");
    expect(document.body.innerHTML).not.toContain("secret-token");
    expect(page()).toContain("not endorsed or certified by TMDB");
  });

  it("finds films and shows together, and releases only when asked", async () => {
    replies["GET /api/v1/metadata"] = [json(200, { configured: true })];
    replies["GET /api/v1/titles/trending"] = [json(200, { titles: [] })];
    replies["POST /api/v1/titles"] = [
      json(200, { titles: [title("movie", 1), title("show", 1, true)] }),
    ];
    replies["GET /api/v1/titles/show/1"] = [
      json(200, { seasons: [{ number: 1, name: "Season 1", episodes: 1 }] }),
    ];
    replies["GET /api/v1/titles/show/1/season/1"] = [
      json(200, { episodes: [{ number: 2, name: "Two", aired: null }] }),
    ];
    replies["POST /api/v1/search"] = [
      json(200, { releases: [{ ...release, id: "abc" }] }),
    ];
    replies["POST /api/v1/downloads"] = [json(200, { outcome: "added" })];
    render(App);
    const input = await screen.findByLabelText("Title");
    await fireEvent.input(input, { target: { value: "same name" } });
    await fireEvent.submit(input.closest("form") as HTMLFormElement);
    await shows("2 titles.");
    expect(page()).toContain("Film · 1999");
    expect(page()).toContain("Anime · Series · 1999");
    expect(page()).toContain("No poster");
    expect(document.querySelector("b")).toBeNull();
    expect(
      document.querySelector('img[src="/api/v1/posters/abc123.jpg"]'),
    ).not.toBeNull();

    await fireEvent.click(button(/Anime · Series/));
    await fireEvent.click(
      await screen.findByRole("button", { name: "Season 1" }),
    );
    await screen.findByRole("list", { name: "Episodes" });
    expect(calls()).not.toContain("POST /api/v1/search");
    await fireEvent.click(button("Find whole season 1"));
    await shows("1 release.");
    expect(
      request.mock.calls.find(
        ([path]) => String(path) === "/api/v1/search",
      )?.[1]?.body,
    ).toBe(JSON.stringify({ query: "Same <b>Name</b> S01" }));
    request.mockClear();
    await fireEvent.click(button("Close"));
    expect(screen.queryByRole("dialog")).toBeNull();
    await fireEvent.click(button("Find releases of episode 2"));
    await shows("Show S01E02 1080p");
    await fireEvent.click(button("Download Show S01E02 1080p"));
    await shows("Added to qBittorrent.");
    expect(
      request.mock.calls.find(
        ([path]) => String(path) === "/api/v1/downloads",
      )?.[1]?.body,
    ).toBe(
      JSON.stringify({
        id: "abc",
        kind: "anime",
        target: { kind: "show", id: 1, season: 1, episode: 2 },
      }),
    );
    const sent = request.mock.calls.find(
      ([path]) => String(path) === "/api/v1/search",
    )?.[1]?.body as string;
    expect(JSON.parse(sent)).toEqual({ query: "Same <b>Name</b> S01E02" });
  });

  it("shows a title's cast and rating, and follows a recommendation and back", async () => {
    const about = (id: number, name: string, over: object = {}) =>
      json(200, {
        title: { ...title("movie", id), title: name, overview: `${name}.` },
        tagline: "",
        score: 78,
        votes: 1200,
        runtime: 97,
        genres: ["Drama"],
        makers: ["Dee"],
        backdrop: "wide1.jpg",
        cast: [{ name: "Ann", role: "Hero", photo: null }],
        similar: [],
        ...over,
      });
    replies["GET /api/v1/metadata"] = [json(200, { configured: true })];
    replies["GET /api/v1/titles/trending"] = [
      json(200, { titles: [{ ...title("movie", 1), title: "First" }] }),
    ];
    replies["GET /api/v1/details/movie/1"] = [
      about(1, "First", {
        similar: [{ ...title("movie", 2), title: "Second" }],
      }),
    ];
    replies["GET /api/v1/details/movie/2"] = [
      about(2, "Second", { score: null, cast: [] }),
    ];
    render(App);
    await fireEvent.click(await screen.findByRole("button", { name: /First/ }));
    await shows("★ 7.8 / 10 from 1,200 votes on TMDB");
    expect(page()).toContain("1h 37m");
    expect(page()).toContain("Directed by Dee");
    expect(page()).toContain("Ann Hero");
    expect(
      document.querySelector('img[src="/api/v1/backdrops/wide1.jpg"]'),
    ).not.toBeNull();

    await fireEvent.click(button(/Second/));
    await shows("Second.");
    expect(page()).not.toContain("★");
    await fireEvent.click(button("Back"));
    await shows("First.");
    await fireEvent.click(button("Back to results"));
    await shows("Trending this week");
  });

  it("lists the library by how things stand, and opens a title", async () => {
    const held = (name: string, id: number, state: string) => ({
      ...title("movie", id),
      title: name,
      monitored: true,
      state,
      progress: state === "downloading" ? 40 : null,
      units: [],
    });
    replies["GET /api/v1/metadata"] = [json(200, { configured: true })];
    replies["GET /api/v1/titles/trending"] = [json(200, { titles: [] })];
    replies["GET /api/v1/library"] = [
      json(200, {
        titles: [held("Got", 1, "downloaded"), held("Later", 2, "wanted")],
      }),
    ];
    replies["POST /api/v1/library/movie/2/have"] = [
      json(200, {
        titles: [
          {
            ...held("Later", 2, "have"),
            units: [
              { season: null, episode: null, state: "have", progress: null },
            ],
          },
        ],
      }),
    ];
    render(App);
    await visit("Library");
    await shows("Later");
    await fireEvent.click(button("Downloaded"));
    expect(screen.queryByRole("button", { name: /Later/ })).toBeNull();
    await fireEvent.click(button("Wanted"));
    await fireEvent.click(button(/Later/));
    await fireEvent.click(
      await screen.findByRole("button", { name: "I already have this" }),
    );
    await screen.findByRole("button", { name: "✓ I have this" });
  });

  it("says what automatic downloading will do before it is switched on", async () => {
    replies["GET /api/v1/metadata"] = [json(200, { configured: true })];
    replies["GET /api/v1/titles/trending"] = [
      json(200, { titles: [title("movie", 1)] }),
    ];
    replies["POST /api/v1/library/movie/1/auto"] = [
      auto({
        titles: [{ kind: "movie", id: 1, since: "2027-01-01", released: null }],
      }),
    ];
    render(App);
    await fireEvent.click(
      await screen.findByRole("button", { name: /Film · 1999/ }),
    );
    await shows("by itself, without asking");
    expect(page()).toContain("1080p or 720p, up to 15 GiB, at least 3 seeds");
    expect(page()).toContain("At most 10 downloads a day.");
    expect(page()).toContain("Sent to http://qbit:8080 in category films.");
    expect(page()).toContain("switched off overall");
    await fireEvent.click(button("Download automatically"));
    await shows("✓ Downloading automatically");
    expect(page()).toContain("no release date");
    const [, init] =
      request.mock.calls.find(
        ([path]) => String(path) === "/api/v1/library/movie/1/auto",
      ) ?? [];
    expect(init?.body).toBe(JSON.stringify({ auto: true }));
  });

  it("saves the rules of automatic downloading", async () => {
    replies["GET /api/v1/auto"] = [
      auto({ paused: "Mediarr has restarted since this was switched on." }),
    ];
    replies["POST /api/v1/auto"] = [auto({ enabled: true })];
    render(App);
    await visit("Releases");
    await shows("Mediarr has restarted since this was switched on.");
    await fireEvent.click(
      screen.getByRole("checkbox", { name: "Download automatically" }),
    );
    await fireEvent.click(screen.getByRole("checkbox", { name: "720p" }));
    await fireEvent.submit(
      button("Save automatic downloads").closest("form") as HTMLFormElement,
    );
    await shows("Saved.");
    const [, init] =
      request.mock.calls.find(
        ([path, sent]) =>
          String(path) === "/api/v1/auto" && sent?.method === "POST",
      ) ?? [];
    expect(JSON.parse(String(init?.body))).toEqual({
      enabled: true,
      resolutions: [1080],
      film_gib: 15,
      episode_gib: 4,
      min_seeds: 3,
    });
  });

  it("says to connect Prowlarr when releases cannot be asked for", async () => {
    replies["GET /api/v1/metadata"] = [json(200, { configured: true })];
    replies["GET /api/v1/titles/trending"] = [json(200, { titles: [] })];
    replies["POST /api/v1/titles"] = [
      json(200, { titles: [title("movie", 1)] }),
    ];
    replies["POST /api/v1/search"] = [
      json(409, {
        error: { code: "prowlarr_not_set", message: "Connect Prowlarr first." },
      }),
    ];
    render(App);
    const input = await screen.findByLabelText("Title");
    await fireEvent.input(input, { target: { value: "x" } });
    await fireEvent.submit(input.closest("form") as HTMLFormElement);
    await fireEvent.click(
      await screen.findByRole("button", { name: /Film · 1999/ }),
    );
    await fireEvent.click(button("Find releases"));
    await shows("Connect Prowlarr first.");
  });
});

describe("downloading", () => {
  beforeEach(() => (replies["GET /api/v1/session"] = [account]));

  const found = {
    title: "A release",
    indexer: "Mine",
    size: null,
    seeders: null,
    leechers: null,
    age_days: null,
    id: "abc",
  };

  it("connects qBittorrent, keeping no copy of the password", async () => {
    replies["POST /api/v1/downloader"] = [
      json(200, { url: "http://qbit:8080", films: "", shows: "", anime: "" }),
    ];
    render(App);
    await visit("Releases");
    const type = (label: string, value: string) =>
      fireEvent.input(screen.getByLabelText(label), { target: { value } });
    await waitFor(() => screen.getByLabelText("qBittorrent address"));
    await type("qBittorrent address", "http://qbit:8080");
    await type("User name", "admin");
    await type("Password", "canary-password");
    await fireEvent.submit(
      screen.getByLabelText("Password").closest("form") as HTMLFormElement,
    );
    await shows("qBittorrent is connected.");
    expect(document.body.innerHTML).not.toContain("canary-password");
  });

  it("saves a category for each sort without the password again", async () => {
    replies["GET /api/v1/downloader"] = [
      json(200, { url: "http://qbit:8080", films: "f", shows: "", anime: "" }),
    ];
    replies["POST /api/v1/downloader/categories"] = [
      json(200, {
        url: "http://qbit:8080",
        films: "f",
        shows: "tv",
        anime: "",
      }),
    ];
    render(App);
    await visit("Releases");
    const shows_ = await screen.findByLabelText("TV category (optional)");
    await fireEvent.input(shows_, { target: { value: "tv" } });
    await fireEvent.submit(shows_.closest("form") as HTMLFormElement);
    await shows("Categories saved.");
    const sent = request.mock.calls.find(
      ([path]) => String(path) === "/api/v1/downloader/categories",
    )?.[1]?.body as string;
    expect(JSON.parse(sent)).toEqual({ films: "f", shows: "tv", anime: "" });
  });

  it("sorts releases by size and by seeds", async () => {
    const one = (name: string, size: string, seeders: number) => ({
      ...found,
      id: name,
      title: `${name} 1080p WEB-DL`,
      size,
      seeders,
    });
    replies["GET /api/v1/prowlarr"] = [json(200, { url: "http://p:9696" })];
    replies["POST /api/v1/search"] = [
      json(200, {
        releases: [one("Big", "9000", 50), one("Small", "100", 2)],
      }),
    ];
    render(App);
    await visit("Releases");
    const input = await screen.findByLabelText("Film or show");
    await fireEvent.input(input, { target: { value: "x" } });
    await fireEvent.submit(input.closest("form") as HTMLFormElement);
    await screen.findByRole("table", { name: "Releases" });
    const first = () => document.querySelector("tbody .title")?.textContent;
    expect(first()).toBe("Big 1080p WEB-DL");
    expect(page()).toContain("1080p WEB-DL");
    await fireEvent.click(button("Size"));
    expect(first()).toBe("Small 1080p WEB-DL");
    await fireEvent.click(button(/^Seeds/));
    expect(first()).toBe("Big 1080p WEB-DL");
  });

  it("sends a release at one press", async () => {
    replies["GET /api/v1/prowlarr"] = [json(200, { url: "http://p:9696" })];
    replies["POST /api/v1/search"] = [json(200, { releases: [found] })];
    replies["POST /api/v1/downloads"] = [json(200, { outcome: "added" })];
    render(App);
    await visit("Releases");
    const input = await screen.findByLabelText("Film or show");
    await fireEvent.input(input, { target: { value: "x" } });
    await fireEvent.submit(input.closest("form") as HTMLFormElement);
    const start = await screen.findByRole("button", {
      name: "Download A release",
    });
    expect(calls()).not.toContain("POST /api/v1/downloads");
    await fireEvent.click(start);
    await shows("Added to qBittorrent.");
    const sent = request.mock.calls.find(
      ([path]) => String(path) === "/api/v1/downloads",
    )?.[1]?.body as string;
    expect(JSON.parse(sent)).toEqual({ id: "abc" });
  });
});

describe("the licence", () => {
  it("offers the source code on every screen", async () => {
    replies["GET /api/v1/session"] = [signedOut];
    render(App);
    const link = screen.getByRole("link", { name: "Source code" });
    expect(link.getAttribute("href")).toBe(
      "https://github.com/Rackoy06/mediarr/tree/main",
    );
  });
});

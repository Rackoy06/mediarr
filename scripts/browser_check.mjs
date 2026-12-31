// Drives the sign-in page of the real binary in headless browsers that are already installed.
//
// Usage: node scripts/browser_check.mjs PATH_TO_BINARY [SCREENSHOT_DIRECTORY]
//
// Windows. Uses a temporary configuration directory, a made-up account and a new
// temporary profile for each browser. Installs nothing and changes no settings. Stops only
// processes it started, and deletes only the one temporary directory it created.
// Exit code 0 means every installed browser passed; if none is installed nothing was
// verified and the exit code is 1.

import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import {
  existsSync, lstatSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, statSync,
  writeFileSync,
} from "node:fs";
import { createServer as createHttp } from "node:http";
import { connect, createServer } from "node:net";
import { tmpdir } from "node:os";
import { basename, dirname, join, resolve } from "node:path";

const BINARY = resolve(process.argv[2]);
const SHOTS = process.argv[3] ? resolve(process.argv[3]) : null;
const PASSWORD = "zebra-quilt-canary-7391";
const WRONG = "walnut-ferry-canary-4826";
const BROWSERS = [
  ["edge", "C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe"],
  ["chrome", "C:/Program Files/Google/Chrome/Application/chrome.exe"],
  ["firefox", "C:/Program Files/Mozilla Firefox/firefox.exe"],
];

const sleep = (ms) => new Promise((done) => setTimeout(done, ms));

async function until(check, what, ms = 20_000) {
  const end = Date.now() + ms;
  for (;;) {
    const found = await check().catch(() => false);
    if (found) return found;
    if (Date.now() > end) throw new Error(`timed out waiting for ${what}`);
    await sleep(50);
  }
}

const exited = (child) => child.exitCode !== null || child.signalCode !== null;

/** Waits for a child to end; false if it is still running after `ms`. */
async function ends(child, ms) {
  if (exited(child)) return true;
  let timer;
  const done = await Promise.race([
    new Promise((resolve_) => child.once("exit", () => resolve_(true))),
    new Promise((resolve_) => (timer = setTimeout(() => resolve_(false), ms))),
  ]);
  clearTimeout(timer);
  return done;
}

/** A child started here. A failure to start shows as an early exit. */
function start_(executable, args, options) {
  const child = spawn(executable, args, options);
  child.on("error", () => {});
  return child;
}

const listening = (port, host) =>
  new Promise((done) => {
    const socket = connect({ port, host });
    socket.once("connect", () => (socket.destroy(), done(true)));
    socket.once("error", () => done(false));
  });

async function freePort() {
  const server = createServer();
  await new Promise((done) => server.listen(0, "127.0.0.1", done));
  const { port } = server.address();
  await new Promise((done) => server.close(done));
  return port;
}

/** A JSON request and response channel over a WebSocket, for both protocols. */
async function channel(url) {
  const socket = new WebSocket(url);
  const waiting = new Map();
  await new Promise((done, fail) => {
    const timer = setTimeout(() => fail(new Error(`no connection to ${url}`)), 20_000);
    socket.onopen = () => (clearTimeout(timer), done());
    socket.onerror = () => (clearTimeout(timer), fail(new Error(`cannot connect to ${url}`)));
  });
  socket.onclose = () => {
    for (const pending of waiting.values()) pending.fail(new Error(`${pending.method}: closed`));
    waiting.clear();
  };
  let next = 0;
  socket.onmessage = ({ data }) => {
    const message = JSON.parse(data);
    const pending = waiting.get(message.id);
    if (!pending) return;
    waiting.delete(message.id);
    if (message.error)
      pending.fail(new Error(`${pending.method}: ${JSON.stringify(message.error)} ${message.message ?? ""}`));
    else pending.done(message.result);
  };
  return (method, params = {}) =>
    new Promise((done, fail) => {
      const id = ++next;
      const timer = setTimeout(() => (waiting.delete(id), fail(new Error(`${method}: no answer`))), 30_000);
      waiting.set(id, {
        method,
        done: (value) => (clearTimeout(timer), done(value)),
        fail: (error) => (clearTimeout(timer), fail(error)),
      });
      socket.send(JSON.stringify({ id, method, params }));
    });
}

/**
 * Asks the browser to quit through its own protocol, which also ends a browser that has
 * moved to another process. If the process started here is still running after that, it
 * and its children are killed by its process ID. Nothing else is ever stopped.
 */
async function shut(child, quit, port) {
  if (quit) await quit().catch(() => {});
  if (!(await ends(child, 10_000))) {
    try {
      execFileSync("taskkill", ["/T", "/F", "/PID", String(child.pid)], { stdio: "ignore", timeout: 10_000 });
    } catch {
      // It ended in between.
    }
    if (!(await ends(child, 5_000))) throw new Error(`browser process ${child.pid} did not stop`);
  }
  if (port)
    await until(async () => !(await listening(port, "127.0.0.1")), "the browser to close its port", 10_000);
}

async function chromium(executable, profile) {
  const child = start_(executable, [
    "--headless=new", "--remote-debugging-port=0", `--user-data-dir=${profile}`,
    "--no-first-run", "--no-default-browser-check", "--disable-gpu", "about:blank",
  ], { stdio: "ignore" });
  let port = 0;
  let send;
  const close = () => shut(child, send && (() => send("Browser.close")), Number(port));
  try {
  const portFile = join(profile, "DevToolsActivePort");
  port = await until(
    async () => existsSync(portFile) && readFileSync(portFile, "utf8").split("\n")[0],
    "the browser",
  );
  const target = await until(async () => {
    const list = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
    return list.find((entry) => entry.type === "page");
  }, "a page");
  send = await channel(target.webSocketDebuggerUrl);
  const evaluate = async (expression) => {
    const { result, exceptionDetails } = await send("Runtime.evaluate", {
      expression, awaitPromise: true, returnByValue: true,
    });
    if (exceptionDetails) throw new Error(exceptionDetails.text);
    return result.value;
  };
  const key = async (name, code, text) => {
    const event = { key: name, code: name, windowsVirtualKeyCode: code };
    await send("Input.dispatchKeyEvent", { type: "keyDown", ...event, ...(text && { text }) });
    await send("Input.dispatchKeyEvent", { type: "keyUp", ...event });
  };
  return {
    close,
    evaluate,
    goto: (url) => send("Page.navigate", { url }),
    type: (text) => send("Input.insertText", { text }),
    tab: () => key("Tab", 9),
    enter: () => key("Enter", 13, "\r"),
    cookies: async () =>
      (await send("Network.getAllCookies")).cookies.map((c) => ({
        name: c.name, value: c.value, httpOnly: c.httpOnly, secure: c.secure,
        sameSite: c.sameSite, domain: c.domain,
      })),
    viewport: (width, height) =>
      send("Emulation.setDeviceMetricsOverride", {
        width, height, deviceScaleFactor: 1, mobile: false,
      }),
    screenshot: async () => (await send("Page.captureScreenshot", { format: "png" })).data,
    colorScheme: (value) =>
      send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value }] }),
    version: async () => (await send("Browser.getVersion")).product,
  };
  } catch (error) {
    await close();
    throw error;
  }
}

async function firefox(executable, profile) {
  const port = await freePort();
  const child = start_(executable, [
    "--headless", "--no-remote", "--profile", profile, `--remote-debugging-port=${port}`,
  ], { stdio: "ignore" });
  let send;
  const close = () => shut(child, send && (() => send("browser.close")), port);
  try {
  await until(() => listening(port, "127.0.0.1"), "the browser");
  send = await channel(`ws://127.0.0.1:${port}/session`);
  const session = await send("session.new", { capabilities: {} });
  const { contexts } = await send("browsingContext.getTree");
  const context = contexts[0].context;
  const evaluate = async (expression) => {
    const reply = await send("script.evaluate", {
      // Returned as text, so that no remote value format has to be decoded.
      expression: `Promise.resolve(${expression}).then((value) => JSON.stringify(value ?? null))`,
      target: { context }, awaitPromise: true,
    });
    if (reply.type !== "success") throw new Error(JSON.stringify(reply.exceptionDetails));
    return JSON.parse(reply.result.value);
  };
  const keys = (text) =>
    send("input.performActions", {
      context,
      actions: [{
        type: "key", id: "keyboard",
        actions: [...text].flatMap((value) => [
          { type: "keyDown", value }, { type: "keyUp", value },
        ]),
      }],
    });
  return {
    close,
    evaluate,
    goto: (url) => send("browsingContext.navigate", { context, url, wait: "complete" }),
    type: keys,
    tab: () => keys("\uE004"),
    enter: () => keys("\uE007"),
    cookies: async () =>
      (await send("storage.getCookies")).cookies.map((c) => ({
        name: c.name, value: c.value.value, httpOnly: c.httpOnly, secure: c.secure,
        sameSite: c.sameSite, domain: c.domain,
      })),
    viewport: (width, height) =>
      send("browsingContext.setViewport", { context, viewport: { width, height } }),
    screenshot: async () =>
      (await send("browsingContext.captureScreenshot", { context })).data,
    version: async () => `Firefox/${session.capabilities.browserVersion}`,
  };
  } catch (error) {
    await close();
    throw error;
  }
}

// Everything written goes below this one directory, made here.
const PREFIX = "mediarr-browser-";
const root = realpathSync(mkdtempSync(join(tmpdir(), PREFIX)));
const config = join(root, "config");

/** Deletes the directory made above, and only if it is still plainly that. */
function removeRoot() {
  const ours =
    dirname(root) === realpathSync(tmpdir()) &&
    basename(root).startsWith(PREFIX) &&
    lstatSync(root).isDirectory() &&
    realpathSync(root) === root;
  if (!ours) throw new Error(`not removing ${root}: it is not the directory made here`);
  rmSync(root, { recursive: true, force: true, maxRetries: 25, retryDelay: 200 });
}

const list = join(config, "password-blocklist.txt");
const settings = join(config, "settings.json");
const port = await freePort();
const origin = `http://mediarr.localhost:${port}`;
const environment = { ...process.env, MEDIARR_CONFIG_DIR: config, MEDIARR_BIND: `127.0.0.1:${port}` };
delete environment.MEDIARR_DEV_SEARCH_FIXTURE_PORT;
const fixturePort = await freePort();
let server = null;
let log = "";

async function start(optIn = "1", extra = {}) {
  server = start_(BINARY, [], {
    env: { ...environment, MEDIARR_DEV_SIGNIN: optIn, ...extra }, stdio: ["ignore", "pipe", "pipe"],
  });
  for (const stream of [server.stdout, server.stderr]) stream?.on("data", (data) => (log += data));
  const up = async (host) => {
    await until(async () => exited(server) || (await listening(port, host)), "the server");
    if (exited(server)) throw new Error(`the server exited: ${log.slice(-500)}`);
  };
  await up("127.0.0.1");
  if (optIn === "1") await up("::1");
}

async function stop() {
  const child = server;
  server = null;
  if (!child || exited(child)) return;
  child.kill();
  if (!(await ends(child, 10_000))) throw new Error(`server process ${child.pid} did not stop`);
}

// Another program's page, on the same name and another port.
const other = createHttp((_, response) => {
  response.writeHead(200, { "Content-Type": "text/html" });
  response.end("<!doctype html><title>other</title>");
});
let elsewhere = "";

async function check(name, executable) {
  const profile = join(root, `profile-${name}`);
  mkdirSync(profile);
  const browser = await (name === "firefox" ? firefox : chromium)(executable, profile);
  const { evaluate, goto, type, tab, enter } = browser;
  const ok = (what) => console.log(`ok  ${name}: ${what}`);
  const body = () => evaluate("document.body.innerText");
  const shows = (text) => until(async () => (await body()).includes(text), `"${text}"`);
  const focused = () => evaluate("document.activeElement.id || document.activeElement.tagName");
  const click = (label) =>
    evaluate(`[...document.querySelectorAll("button")].find((b) => b.textContent.trim() === ${JSON.stringify(label)}).click()`);
  const open = async (url, text) => {
    await goto("about:blank");
    await goto(url);
    await shows(text);
  };
  const session = async () =>
    (await browser.cookies()).filter((c) => c.name === "__Host-mediarr_session");
  const status = (init) =>
    evaluate(`fetch("/api/v1/session", ${JSON.stringify(init)}).then((r) => r.status)`);
  // One capture per colour scheme, each only after the page has taken that background.
  const shoot = async (view) => {
    if (!SHOTS || name !== "edge") return;
    for (const [scheme, background] of [["light", "rgb(248, 246, 252)"], ["dark", "rgb(23, 19, 31)"]]) {
      await browser.colorScheme(scheme);
      await until(
        async () => (await evaluate("getComputedStyle(document.body).backgroundColor")) === background,
        `the ${scheme} background`,
      );
      // Two frames, so that a scrolled page has been drawn again before it is captured.
      await evaluate("new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)))");
      writeFileSync(join(SHOTS, `purple-${view}-${scheme}.png`),
        Buffer.from(await browser.screenshot(), "base64"));
    }
    await browser.colorScheme("");
  };
  const submit = async (password) => {
    // The form moves focus to the password field after a failed attempt.
    await evaluate(`(() => {
      const name = document.getElementById("username");
      name.value = "sam";
      name.dispatchEvent(new Event("input", { bubbles: true }));
      document.getElementById("password").focus();
    })()`);
    await type(password);
    await enter();
  };

  try {
    console.log(`== ${await browser.version()}`);
    rmSync(settings, { force: true });
    await start();
    await open(`${origin}/`, "For development on this computer only.");
    // Firefox allows this only once a web page is loaded.
    await browser.viewport(1280, 800);
    assert.equal(await focused(), "H2");
    await shoot("sign-in-form-1280x800");

    // Keyboard only.
    await tab();
    assert.equal(await focused(), "username");
    await type("sam");
    await tab();
    assert.equal(await focused(), "password");
    await type(WRONG);
    await enter();
    await shows("may no longer be used");
    await until(async () => (await focused()) === "password", "focus on the password");
    assert.equal(await evaluate("document.getElementById('password').value"), "");
    assert.equal(await evaluate("location.href"), `${origin}/`);
    await shoot("sign-in-refused-1280x800");
    await type(PASSWORD);
    await enter();
    await shows("Signed in as sam");
    await shows("Movies");
    assert.equal(await focused(), "H2");
    ok("keyboard sign-in, with the password cleared and nothing in the address");

    const [cookie, ...more] = await session();
    assert.equal(more.length, 0);
    assert.ok(cookie.httpOnly && cookie.secure);
    assert.equal(String(cookie.sameSite).toLowerCase(), "strict");
    assert.equal(cookie.domain, "mediarr.localhost");
    assert.equal(await evaluate("document.cookie"), "");
    assert.equal(await evaluate("localStorage.length + sessionStorage.length"), 0);
    assert.ok(!(await body()).includes("canary"));
    assert.equal(await evaluate("document.getAnimations().length"), 0);
    ok("cookie is Secure, HttpOnly, Strict, unreadable by script; nothing stored");
    await shoot("signed-in-1280x800");
    await browser.viewport(390, 844);
    assert.equal(await evaluate("document.documentElement.scrollWidth <= innerWidth"), true);
    await shoot("signed-in-390x844");
    await browser.viewport(1280, 800);

    await open(`${origin}/`, "Signed in as sam");
    ok("reload keeps the session");

    // Written while running: seen only after a restart, which also ends the session.
    await shows("there was no settings.json");
    writeFileSync(settings, '{"version": 1, "modules": {"enabled": []}}');
    await open(`${origin}/`, "there was no settings.json");
    await stop();
    await start();
    await open(`${origin}/`, "For development on this computer only.");
    await submit(PASSWORD);
    await shows("Read from settings.json when Mediarr started.");
    await browser.viewport(1280, 1200);
    await shoot("setup-1280x1200");
    await browser.viewport(390, 844);
    assert.equal(await evaluate("document.documentElement.scrollWidth <= innerWidth"), true);
    await evaluate("document.getElementById('setup').scrollIntoView()");
    await shoot("setup-390x844");
    await browser.viewport(1280, 800);
    ok("setup shows the settings read at start, and changes only after a restart");

    await shows("Database schema at start");
    assert.match(await body(), /Version\s+0\.0\.0/);
    assert.match(await body(), /Database schema at start\s+2/);
    await click("Refresh system details");
    await until(async () => (await body()).includes("Running for"), "the uptime");
    await browser.viewport(1280, 1500);
    await shoot("system-1280x1500");
    await browser.viewport(390, 844);
    await evaluate("document.getElementById('system').scrollIntoView()");
    assert.equal(await evaluate("document.documentElement.scrollWidth <= innerWidth"), true);
    await shoot("system-390x844");
    await browser.viewport(1280, 800);
    await stop();
    await click("Refresh system details");
    await shows("The system details could not be loaded.");
    await start();
    await click("Refresh system details");
    await shows("Your session has ended.");
    await submit(PASSWORD);
    await shows("Signed in as sam");
    ok("system details are current or say they could not be loaded");

    await shows("No check has run since Mediarr started.");
    await click("Check database");
    await shows("No problems found.");
    assert.equal(await evaluate("document.querySelectorAll('#check').length"), 1);
    await browser.viewport(1280, 1900);
    await shoot("check-1280x1900");
    await browser.viewport(390, 844);
    await evaluate("document.getElementById('check').scrollIntoView()");
    assert.equal(await evaluate("document.documentElement.scrollWidth <= innerWidth"), true);
    await shoot("check-390x844");
    await browser.viewport(1280, 800);
    await open(`${origin}/`, "No problems found.");
    await stop();
    await start();
    await open(`${origin}/`, "For development on this computer only.");
    await submit(PASSWORD);
    await shows("No check has run since Mediarr started.");
    ok("a check runs when asked, keeps its result over a reload and is forgotten by a restart");

    await open(`${elsewhere}/`, "");
    const attempt = await evaluate(`fetch("${origin}/api/v1/session", {
      method: "DELETE", credentials: "include", headers: { "X-Mediarr-Request": "1" },
    }).then(() => "sent", () => "blocked")`);
    assert.equal(attempt, "blocked");
    await evaluate(`fetch("${origin}/api/v1/session", {
      method: "POST", mode: "no-cors", credentials: "include", body: "{}",
    }).then(() => "sent", () => "blocked")`);
    await open(`${origin}/`, "Signed in as sam");
    ok("a page on another port cannot sign out or change anything");

    for (const alias of [`http://localhost:${port}/`, `http://127.0.0.1:${port}/`]) {
      await open(alias, "Sign-in works only at");
      assert.equal(await evaluate("document.querySelector('a').href"), `${origin}/`);
      const headers = { "X-Mediarr-Request": "1", "Content-Type": "application/json" };
      assert.equal(await status({ method: "POST", headers, body: "{}" }), 403);
    }
    await shoot("sign-in-wrong-address-1280x800");
    ok("localhost and 127.0.0.1 are refused and point to the canonical address");

    await open(`${origin}/`, "Signed in as sam");
    await click("Sign out");
    await shows("You are signed out.");
    assert.equal((await session()).length, 0);
    await open(`${origin}/`, "For development on this computer only.");
    ok("sign-out clears the cookie, also after reload");

    await submit(PASSWORD);
    await shows("Signed in as sam");
    await shows("Movies");
    await stop();
    await start();
    await click("Reload list");
    await shows("Your session has ended.");
    ok("a session ended by restart returns to the form");

    await stop();
    await submit(PASSWORD);
    await shows("Mediarr did not answer.");
    await start();
    writeFileSync(list, "bad\n\n");
    await submit(PASSWORD);
    await shows("Sign-in is not possible at the moment.");
    writeFileSync(list, "made-up entry\n");
    await stop();
    await start();
    for (let attempt = 0; attempt < 5; attempt++) {
      await submit(WRONG);
      await until(
        async () => (await evaluate("document.getElementById('password').readOnly")) === false
          && (await body()).includes("may no longer be used"),
        "a refusal",
      );
    }
    await submit(PASSWORD);
    await shows("Too many attempts. Wait 1 second");
    ok("unreachable server, unusable list and throttling are explained");
    await stop();

    // The development test server and its module, switched on and off by restarts.
    const searching = { MEDIARR_DEV_SEARCH_FIXTURE_PORT: String(fixturePort) };
    const search = async (text) => {
      await evaluate(`(() => {
        const box = document.getElementById("query");
        box.value = ${JSON.stringify(text)};
        box.dispatchEvent(new Event("input", { bubbles: true }));
        box.focus();
      })()`);
      await enter();
    };
    const signIn = async (extra) => {
      await start("1", extra);
      await open(`${origin}/`, "For development on this computer only.");
      await submit(PASSWORD);
      await shows("Signed in as sam");
      await shows("Read from settings.json");
    };
    await signIn(searching);
    assert.equal(await evaluate("document.getElementById('query')"), null);
    await shows("test fixture only");
    await stop();
    writeFileSync(settings, '{"version": 1, "modules": {"enabled": ["indexers"]}}');
    const testServer = start_("python", ["-I", join(import.meta.dirname, "search_fixture.py"),
      String(fixturePort)], { stdio: "ignore" });
    try {
      await until(() => listening(fixturePort, "127.0.0.1"), "the test server");
      await signIn(searching);
      await shows("A test fixture only");
      await search("harbour");
      await shows("3 results.");
      assert.equal(await evaluate("document.querySelectorAll('[aria-label=\"Search results\"] a').length"), 0);
      await browser.viewport(1280, 1000);
      await evaluate("document.getElementById('search').scrollIntoView()");
      await shoot("search-1280x1000");
      await browser.viewport(390, 844);
      await evaluate("document.getElementById('search').scrollIntoView()");
      assert.equal(await evaluate("document.documentElement.scrollWidth <= innerWidth"), true);
      await shoot("search-390x844");
      await search("hostile");
      await shows("onerror=alert(1)");
      assert.equal(await evaluate("document.querySelectorAll('[aria-label=\"Search results\"] :is(img, a)').length"), 0);
      assert.equal(await evaluate("document.documentElement.scrollWidth <= innerWidth"), true);
      await browser.viewport(1280, 1000);
      await search("slow");
      await shows("Searching…");
      await click("Cancel");
      await shows("Search cancelled.");
      // The server has to notice the closed connection: a search asked for within a few
      // hundred milliseconds of cancelling can still be told that one is running.
      await sleep(1_000);
      await search("paper");
      await shows("2 results.");
      await search("broken");
      await shows("something unreadable");
      await search("slow");
      await shows("The test server took too long.");
      await search("error");
      await shows("something unreadable");
      await search("paper");
      await shows("Wait ");
      ok("test search: results as text, cancel, failures and waiting are explained");
      await stop();
      testServer.kill();
      await ends(testServer, 10_000);
      await signIn(searching);
      await search("paper");
      await until(async () => /could not be reached|took too long/.test(await body()), "no test server");
      await stop();
      writeFileSync(settings, '{"version": 1, "modules": {"enabled": []}}');
      await signIn(searching);
      assert.equal(await evaluate("document.getElementById('query')"), null);
      await stop();
      await signIn({});
      assert.equal(await evaluate("document.getElementById('query')"), null);
      assert.ok(!(await body()).includes("test fixture only"));
      await stop();
      ok("an unavailable test server is said so; disabling removes the search after a restart");
    } finally {
      testServer.kill();
    }

    await start("0");
    await open(`http://127.0.0.1:${port}/`, "Mediarr is running");
    assert.equal(await status({}), 404);
    assert.equal(await evaluate("document.querySelector('form')"), null);
    await shoot("status-sign-in-off-1280x800");
    ok("without the opt-in the status page is shown as before");
    await stop();
  } finally {
    try {
      await stop();
    } finally {
      await browser.close();
    }
  }
}

try {
  await new Promise((done) => other.listen(0, "127.0.0.1", done));
  elsewhere = `http://mediarr.localhost:${other.address().port}`;
  const installed = BROWSERS.filter(([, executable]) => existsSync(executable));
  for (const [name] of BROWSERS.filter((browser) => !installed.includes(browser)))
    console.log(`SKIPPED ${name}: not installed`);
  if (installed.length === 0) {
    console.log("NOT VERIFIED: no browser was available, so nothing was checked.");
    process.exitCode = 1;
  } else {
    mkdirSync(config);
    execFileSync(BINARY, ["init"], { env: environment, stdio: "ignore", timeout: 30_000 });
    // A made-up password, sent on standard input.
    execFileSync("python", ["-I", join(import.meta.dirname, "make_test_account.py"),
      BINARY, config, "sam"], { input: `${PASSWORD}\n`, stdio: ["pipe", "ignore", "pipe"], timeout: 60_000 });
    writeFileSync(list, "made-up entry\n");
    const database = readFileSync(join(config, "mediarr.db"));
    for (const [name, executable] of installed) await check(name, executable);
    assert.ok(database.equals(readFileSync(join(config, "mediarr.db"))), "the database changed");
    const wal = join(config, "mediarr.db-wal");
    assert.equal(existsSync(wal) ? statSync(wal).size : 0, 0);
    assert.ok(!log.includes("canary") && !log.includes("argon2"), "a secret was logged");
    console.log("ok  database bytes unchanged, log empty; no password or hash logged");
    console.log(`Browser checks passed in: ${installed.map(([name]) => name).join(", ")}.`);
  }
} finally {
  other.closeAllConnections();
  other.close();
  removeRoot();
}

import { test, expect } from "@playwright/test";
import { spawn } from "node:child_process";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
const dir = mkdtempSync(join(tmpdir(), "katha-e2e-"));
const url = "http://localhost:9147";
let server;
async function boot(strict = false) {
  server = spawn(process.env.KATHA_BIN || "../target/release/katha.exe", [], {
    env: {
      ...process.env,
      KATHA_DATA: dir,
      KATHA_REQUIRE_PAIRING: strict ? "1" : undefined,
    },
    windowsHide: true,
  });
  return new Promise((resolve, reject) => {
    server.on("error", reject);
    server.on("exit", () => reject(Error("Katha exited. Check port 9147.")));
    server.stdout.on("data", (d) => {
      const m = String(d).match(/device: (\w+)/);
      if (m) resolve(m[1]);
    });
  });
}
async function stop() {
  if (server?.exitCode === null && !server.killed) {
    const end = new Promise((r) => server.once("exit", r));
    server.kill();
    await end;
  }
}
test.afterEach(stop);
test("pair, model reset, persistence, origin and revocation", async ({
  page,
  request,
}) => {
  const code = await boot(true);
  await page.setViewportSize({ width: 393, height: 852 });
  await page.goto(url);
  await page.screenshot({ path: "test-results/home.png" });
  expect(
    (await request.post(url + "/api", { data: { op: "state" } })).status(),
  ).toBe(403);
  await page.getByRole("button", { name: "Start Live Voice Call" }).click();
  await page.getByLabel("Pairing code").fill(code);
  await page.getByRole("button", { name: "Pair device", exact: true }).click();
  await expect(page.getByRole("heading", { name: "Settings" })).toBeVisible();
  const api = (op, value = "", id = "") =>
    page.evaluate(
      async (b) => {
        let r = await fetch("/api", {
          method: "POST",
          headers: { "content-type": "application/json", "x-katha": "1" },
          body: JSON.stringify(b),
        });
        return r.ok ? r.json() : r.status;
      },
      { op, value, id },
    );
  expect((await api("state")).voice).toBe("gemini-live-1");
  expect(await api("voice", "obsolete")).toBe(400);
  expect(await api("key", "bad", "google")).toBe(400);
  await api("voice", "gemini-4-live");
  await stop();
  await boot(true);
  await page.reload();
  expect((await api("state")).voice).toBe("gemini-4-live");
  await api("reset");
  const state = await api("state");
  expect(state.voice).toBe("gemini-live-1");
  await api("revoke", "", state.device);
  expect(await api("state")).toBe(401);
});
test("denial never opens voice socket", async ({ page }) => {
  await boot();
  await page.route("**/api", (route) =>
    route.fulfill({
      json:
        route.request().postDataJSON().op === "state"
          ? { device: "test", voice: "gemini-live-1", google: true }
          : [],
    }),
  );
  await page.addInitScript(() => {
    navigator.mediaDevices.getUserMedia = async () => {
      throw new DOMException("denied", "NotAllowedError");
    };
  });
  let opened = false;
  page.on("websocket", () => (opened = true));
  await page.goto(url);
  await page.getByRole("button", { name: "Voice & privacy" }).waitFor();
  await page.getByText("Start Live Voice Call").click();
  await expect(page.getByText(/Microphone permission denied/)).toBeVisible();
  expect(opened).toBe(false);
});
test("fixture duplex call, mute and hang up", async ({ page }) => {
  await boot();
  await page.route("**/api", (route) =>
    route.fulfill({
      json:
        route.request().postDataJSON().op === "state"
          ? { device: "test", voice: "gemini-4-live", google: true }
          : [],
    }),
  );
  await page.addInitScript(() => {
    navigator.mediaDevices.getUserMedia = async () => {
      const a = new AudioContext();
      const dest = a.createMediaStreamDestination();
      return dest.stream;
    };
  });
  let frames = 0,
    heard = false,
    attachment;
  await page.routeWebSocket("**/live", (ws) => {
    ws.onMessage((m) => {
      if (typeof m !== "string") {
        frames++;
      } else if (JSON.parse(m).event === "first played") heard = true;
      else if (JSON.parse(m).document) attachment = JSON.parse(m);
    });
    ws.send(JSON.stringify({ ready: true, state: "Listening" }));
    setTimeout(
      () =>
        ws.send(
          JSON.stringify({
            pcm: Buffer.alloc(48000, 4).toString("base64"),
            seq: 1,
            gen: 2,
            job: "demo",
            section: 0,
          }),
        ),
      250,
    );
  });
  await page.goto(url);
  await page.getByText("Voice & privacy").waitFor();
  await page.getByText("Start Live Voice Call").click();
  await expect.poll(() => heard && frames > 5).toBeTruthy();
  await page.getByLabel("Keyboard", { exact: true }).click();
  await page.getByLabel("Message", { exact: true }).fill("Read in one minute");
  await page.getByText("Use my own text").click();
  await page
    .getByLabel("Story text", { exact: true })
    .fill("The lantern at dusk.");
  await page.getByRole("checkbox", { name: /word for/ }).check();
  await page.getByRole("button", { name: "Send", exact: true }).click();
  await expect(
    page.getByText(/confirm best-effort reading first/),
  ).toBeVisible();
  expect(attachment).toBeUndefined();
  await page.getByRole("checkbox", { name: /I accept/ }).check();
  await page.getByRole("button", { name: "Send", exact: true }).click();
  await expect.poll(() => attachment?.document).toBe("The lantern at dusk.");
  expect(attachment.consent && attachment.verbatim).toBeTruthy();
  await page.getByLabel("Mute", { exact: true }).click();
  await page.waitForTimeout(200);
  const n = frames;
  await page.waitForTimeout(200);
  expect(frames).toBe(n);
  await page.getByLabel("End call").click();
  await expect(page.getByText("Start Live Voice Call")).toBeVisible();
});
test("local access survives refresh, forwarded requests cannot auto-pair", async ({
  page,
  request,
}) => {
  await boot();
  const check = async (extra) =>
    request.post(url + "/api", {
      headers: { Origin: url, "X-Katha": "1", ...extra },
      data: { op: "state" },
    });
  expect((await check({ "X-Forwarded-For": "100.80.0.1" })).status()).toBe(401);
  expect((await check({ Origin: "https://untrusted.invalid" })).status()).toBe(
    403,
  );
  await page.goto(url);
  await page.getByText("Voice & privacy", { exact: true }).first().waitFor();
  await page.getByRole("button", { name: "Gemini 4 Live" }).click();
  await expect(
    page.getByRole("button", { name: "Gemini 4 Live" }),
  ).toHaveAttribute("aria-pressed", "true");
  await page.reload();
  await expect(
    page.getByRole("button", { name: "Gemini 4 Live" }),
  ).toHaveAttribute("aria-pressed", "true");
  await page.getByLabel("Settings", { exact: true }).first().click();
  await expect(page.getByRole("heading", { name: "Settings" })).toBeVisible();
});
test("key entry and writer choice on a phone", async ({ page }) => {
  await boot();
  const prefs = {
    device: "fixture",
    voice: "gemini-live-1",
    writer: "",
    google: false,
    nvidia: false,
    style: "Friendly",
    limit: 120,
  };
  let saves = 0;
  await page.route("**/api", async (route) => {
    const { op, id, value } = route.request().postDataJSON();
    if (op === "key") {
      saves++;
      if (value === "invalid-key")
        return route.fulfill({
          status: 400,
          json: { error: "Invalid credential" },
        });
      prefs[id] = true;
    }
    if (op === "writer") prefs.writer = value;
    if (op === "forget") prefs[id] = false;
    return route.fulfill({
      json:
        op === "history"
          ? []
          : op === "state"
            ? prefs
            : {
                models: [
                  "example/story-small",
                  "example/story-large",
                  "example/embedding",
                ],
              },
    });
  });
  await page.setViewportSize({ width: 393, height: 852 });
  await page.goto(url);
  await page.getByLabel("Settings", { exact: true }).first().click();
  await page.screenshot({ path: "test-results/settings.png" });
  const gem = page.getByRole("region", { name: "Gemini" });
  const field = gem.getByLabel("API key", { exact: true });
  await field.fill("invalid-key");
  expect(saves).toEqual(0);
  await gem.getByLabel("Show Gemini key").click();
  await expect(field).toHaveAttribute("type", "text");
  await gem.getByText("Check & save").click();
  await expect(gem.getByText("Invalid credential")).toBeVisible();
  await expect(field).toHaveAttribute("type", "password");
  await field.fill("test-only-sample");
  await gem.getByText("Check & save").click();
  await expect(gem.getByText("Key saved")).toBeVisible();
  const nv = page.getByRole("region", { name: "NVIDIA" });
  await nv.getByLabel("API key", { exact: true }).fill("fixture-only");
  await nv.getByText("Check & save").click();
  await nv.getByLabel("Search NVIDIA models").fill("large");
  await expect(nv.getByText("example/story-small")).toHaveCount(0);
  await nv.getByText("example/story-large").click();
  await expect(
    nv.getByRole("button", { name: "example/story-large", exact: true }),
  ).toBeVisible();
  await expect(page.getByRole("dialog")).toHaveJSProperty("open", true);
  expect(
    await page
      .locator("dialog")
      .evaluate((d) => d.scrollWidth <= d.clientWidth),
  ).toBeTruthy();
  await page.screenshot({ path: "test-results/saved.png" });
  await gem.getByLabel("Delete Gemini key").click();
  await gem.getByText("Remove Gemini key?").click();
  await expect(gem.getByText("No key")).toBeVisible();
});

test("history uses measured durations, and retry only requeues a failed job once", async ({
  page,
}) => {
  const { DatabaseSync } = await import("node:sqlite");
  await boot();
  await page.goto(url);
  await page.getByText("Voice & privacy").waitFor();
  const db = new DatabaseSync(join(dir, "katha.sqlite"));
  try {
    db.prepare("UPDATE prefs SET writer=?").run("test-writer");
    db.prepare(
      "INSERT INTO jobs(id,request,writer,minutes,section,offset,status,error) VALUES(?,?,?,?,?,?,?,?)",
    ).run(
      "test-history",
      "Timing fixture",
      "test-writer",
      3,
      1,
      48000,
      "failed",
      "Synthetic failure",
    );
    db.prepare("INSERT INTO parts(job,n,script,samples) VALUES(?,?,?,?)").run(
      "test-history",
      0,
      "fixture",
      720000,
    );
    const api = (op) =>
      page.evaluate(async (op) => {
        const r = await fetch("/api", {
          method: "POST",
          headers: { "Content-Type": "application/json", "X-Katha": "1" },
          body: JSON.stringify({ op, id: "test-history" }),
        });
        return r.ok ? r.json() : r.status;
      }, op);
    const row = (await api("history")).find((x) => x[0] === "test-history");
    expect(row[9]).toEqual(30);
    expect(await api("retry")).toEqual({});
    db.prepare("UPDATE jobs SET status=? WHERE id=?").run(
      "ready",
      "test-history",
    );
    expect(await api("retry")).toEqual(400);
    expect(await api("cancel")).toEqual({});
    expect(await api("retry")).toEqual(400);
    expect(await api("delete")).toEqual({});
  } finally {
    db.close();
  }
});

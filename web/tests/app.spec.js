import { test, expect } from "@playwright/test";
import { spawn } from "node:child_process";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
const dir = mkdtempSync(join(tmpdir(), "katha-e2e-"));
let url;
let server;
async function boot(strict = false) {
  server = spawn(process.env.KATHA_BIN || "../target/release/katha.exe", [], {
    env: {
      ...process.env,
      KATHA_DATA: dir,
      KATHA_PORT: "0",
      KATHA_REQUIRE_PAIRING: strict ? "1" : undefined,
    },
    windowsHide: true,
  });
  return new Promise((resolve, reject) => {
    server.on("error", reject);
    server.on("exit", () =>
      reject(Error("Katha exited. Check server startup.")),
    );
    server.stdout.on("data", (d) => {
      const m = String(d).match(/device: (\w+)/);
      if (m) {
        url = String(d).match(/http:\/\/localhost:\d+/)[0];
        resolve(m[1]);
      }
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
  await page.getByText("Story preferences", { exact: true }).click();
  const mode = page.getByRole("combobox", { name: "Playback", exact: true });
  await expect(mode).toHaveValue("continuous");
  await mode.selectOption("precise");
  await expect
    .poll(async () => await api("state"))
    .toMatchObject({ precise: true, continuous: false });
  await mode.selectOption("quick");
  await expect
    .poll(async () => await api("state"))
    .toMatchObject({ precise: false, continuous: false });
  expect(await api("playback", "other")).toBe(400);
  const limit = page.getByLabel("Maximum minutes per story");
  await limit.fill("42");
  await expect.poll(async () => (await api("state")).limit).toBe(42);
  await page.getByRole("button", { name: "Reset preferences" }).click();
  await expect(limit).toHaveValue("120");
  await expect(mode).toHaveValue("continuous");
  await api("voice", "gemini-4-live");
  await stop();
  await boot(true);
  await page.goto(url);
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
    const Context = window.AudioContext;
    window.AudioContext = class extends Context {
      constructor(...args) {
        super(...args);
        window.playback ??= this;
      }
    };
    navigator.mediaDevices.getUserMedia = async () => {
      const a = new AudioContext();
      const dest = a.createMediaStreamDestination();
      return dest.stream;
    };
  });
  let frames = 0,
    suspended = false,
    heard = false,
    attachment;
  await page.routeWebSocket("**/live", (ws) => {
    ws.onMessage((m) => {
      if (typeof m !== "string") {
        frames++;
      } else if (JSON.parse(m).event === "first played") heard = true;
      else if (JSON.parse(m).suspended) suspended = JSON.parse(m).cut;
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
  await page.evaluate(() => window.playback.suspend());
  await expect.poll(() => suspended).toBeTruthy();
  await page.getByLabel("End call").click();
  await expect(page.getByText("Start Live Voice Call")).toBeVisible();
});
test("late reply completion and a real gap produce different audio reports", async ({
  page,
}) => {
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
    navigator.mediaDevices.getUserMedia = async () =>
      new AudioContext().createMediaStreamDestination().stream;
  });
  let live;
  const events = [];
  await page.routeWebSocket("**/live", (ws) => {
    live = ws;
    ws.onMessage((m) => {
      if (typeof m === "string" && JSON.parse(m).event)
        events.push(JSON.parse(m).event);
    });
    ws.send(JSON.stringify({ ready: true }));
  });
  await page.goto(url);
  await page.getByText("Start Live Voice Call").click();
  await expect.poll(() => !!live).toBeTruthy();
  const reply = (gen, seq) =>
    live.send(
      JSON.stringify({
        seq,
        gen,
        job: "",
        pcm: Buffer.alloc(14400, 1).toString("base64"),
      }),
    );
  reply(1, 1);
  await expect.poll(() => events.includes("first played")).toBeTruthy();
  await page.waitForTimeout(700);
  live.send(JSON.stringify({ turnEnd: true }));
  reply(2, 2);
  await page.waitForTimeout(850);
  expect(events).not.toContain("underrun");
  reply(2, 3);
  live.send(JSON.stringify({ turnEnd: true }));
  await expect
    .poll(() => events.filter((e) => e === "underrun").length)
    .toBe(1);
  await page.getByRole("button", { name: "End call" }).click();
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
    db.prepare("UPDATE jobs SET bookmark='1:24000',paused=1 WHERE id=?").run(
      "test-history",
    );
    const row = (await api("history")).find((x) => x[0] === "test-history");
    expect(row[9]).toEqual(30);
    expect(row[10]).toEqual(30);
    expect(await api("retry")).toEqual({});
    expect(
      db.prepare("SELECT paused FROM jobs WHERE id=?").get("test-history")
        .paused,
    ).toBe(0);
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

test("pairing failures are bounded", async ({ request }) => {
  await boot(true);
  for (let i = 0; i < 11; i++) {
    const response = await request.post(url + "/api", {
      headers: { Origin: url, "X-Katha": "1" },
      data: { op: "pair", code: "invalid" },
    });
    expect(response.status()).toBe(i < 10 ? 401 : 429);
  }
});

test("prepared playback drains exactly once across voice reconnect and manual pause", async ({
  page,
}) => {
  await boot();
  await page.route("**/api", (route) =>
    route.fulfill({
      json:
        route.request().postDataJSON().op === "state"
          ? {
              device: "test",
              voice: "gemini-4-live",
              google: true,
              continuous: true,
            }
          : [],
    }),
  );
  await page.addInitScript(() => {
    navigator.mediaDevices.getUserMedia = async () => {
      const ctx = new AudioContext();
      await ctx.resume();
      return ctx.createMediaStreamDestination().stream;
    };
  });
  const reports = [];
  let send;
  await page.routeWebSocket("**/live", (ws) => {
    send = (data) => ws.send(JSON.stringify(data));
    ws.onMessage((m) => {
      if (typeof m === "string") reports.push(JSON.parse(m));
    });
    send({ state: "Listening", ready: true });
  });
  await page.goto(url);
  await page.getByText("Start Live Voice Call").click();
  await expect(page.getByRole("heading", { name: "Listening" })).toBeVisible();
  const job = "cache";
  const starts = [0, 2];
  send({
    state: "Preparing",
    preparing: true,
    job,
    continuous: true,
    recordingSection: 2,
    minutes: 2,
  });
  await expect(page.getByText("Recording section 2 of 2")).toBeVisible();
  await expect(page.getByLabel("Recording progress")).toHaveAttribute(
    "value",
    "1",
  );
  const cache = (gen, section, seq, count, base = 0) =>
    send({
      gen,
      section,
      seq,
      job,
      cached: true,
      continuous: true,
      base,
      pcm: Buffer.alloc(count * 2, 15).toString("base64"),
    });
  send({
    state: "Preparing",
    starts,
    durationSeconds: 3,
    gen: 1,
    job,
    flush: true,
    continuous: true,
  });
  cache(2, 0, 1, 48000);
  cache(3, 1, 2, 24000);
  send({ job, gen: 3, endOfStory: 2 });
  await expect.poll(() => reports.some((d) => d.played > 2000)).toBeTruthy();
  await expect(page.getByLabel("Playback progress")).toHaveAttribute(
    "max",
    "3",
  );
  await expect(page.getByLabel("Recording progress")).toHaveCount(0);
  await page.getByLabel("Pause story", { exact: true }).click();
  await expect.poll(() => reports.some((d) => d.pause)).toBeTruthy();
  const pos = reports.find((d) => d.pause).cursor.played;
  expect(pos).toBeGreaterThan(0);
  expect(pos).toBeLessThan(48000);
  send({ state: "Paused", flush: true, gen: 4, voiceOffline: true });
  await page.getByLabel("Resume story", { exact: true }).click();
  await expect.poll(() => reports.some((d) => d.resume === job)).toBeTruthy();
  send({
    job,
    state: "Preparing",
    starts,
    gen: 5,
    flush: true,
    continuous: true,
    base: pos,
  });
  cache(6, 0, 3, 48000 - pos, pos);
  cache(7, 1, 4, 24000);
  send({ job, gen: 7, endOfStory: 4 });
  send({
    voiceOffline: true,
    notice: "Reconnecting voice controls. Playback continues.",
  });
  await expect(page.getByText(/Reconnecting voice controls/)).toBeVisible();
  send({ voiceOffline: false, ready: true, state: "Narrating", notice: "" });
  await expect
    .poll(() => reports.filter((d) => d.drained), { timeout: 6500 })
    .toEqual([
      expect.objectContaining({ job, section: 1, played: 24000, drained: 4 }),
    ]);
  send({ storyEnded: true, turnEnd: true, preparing: false });
  expect(
    reports.filter(
      (d) => d.cut || d.event === "underrun" || d.event === "overrun",
    ),
  ).toEqual([]);
  await expect(page.getByRole("heading", { name: "Listening" })).toBeVisible();
  await page.getByLabel("End call").click();
});

test("a browser socket reconnect keeps queued samples and never restarts the chapter", async ({
  page,
}) => {
  await boot();
  await page.route("**/api", (route) =>
    route.fulfill({
      json:
        route.request().postDataJSON().op === "state"
          ? {
              device: "test",
              voice: "gemini-4-live",
              google: true,
              continuous: true,
            }
          : [],
    }),
  );
  await page.addInitScript(() => {
    navigator.mediaDevices.getUserMedia = async () => {
      const ctx = new AudioContext();
      await ctx.resume();
      return ctx.createMediaStreamDestination().stream;
    };
    const Node = window.AudioWorkletNode;
    window.playedFrames = [];
    window.AudioWorkletNode = class extends Node {
      constructor(...args) {
        super(...args);
        this.port.addEventListener("message", ({ data: d }) => {
          if (d.job && d.played !== undefined)
            window.playedFrames.push([d.time, d.played]);
        });
        this.port.start();
      }
    };
  });
  const reports = [];
  let opened = 0,
    closed = false;
  const job = "resume-buffer",
    voice = "gemini-4-live";
  await page.routeWebSocket("**/live", (ws) => {
    opened++;
    const send = (d) => ws.send(JSON.stringify(d));
    ws.onMessage((m) => {
      if (typeof m !== "string") return;
      const d = JSON.parse(m);
      reports.push(d);
      if (d.played > 3000 && !closed) {
        closed = true;
        ws.close();
      }
      if (d.continueCache) {
        send({ job, attached: true, voiceOffline: false, state: "Narrating" });
        send({
          job,
          gen: 3,
          seq: 2,
          section: 0,
          base: 120000,
          cached: true,
          continuous: true,
          pcm: Buffer.alloc(48000, 12).toString("base64"),
        });
        send({ job, gen: 3, endOfStory: 2 });
      }
      if (d.drained)
        send({ storyEnded: true, turnEnd: true, preparing: false });
    });
    send({ state: "Listening", ready: true });
    if (opened === 1) {
      send({
        state: "Preparing",
        gen: 1,
        job,
        voice,
        ratio: 1,
        starts: [0],
        continuous: true,
        flush: true,
      });
      send({
        job,
        gen: 2,
        seq: 1,
        section: 0,
        base: 0,
        cached: true,
        continuous: true,
        pcm: Buffer.alloc(240000, 13).toString("base64"),
      });
    }
  });
  await page.goto(url);
  await page.getByText("Start Live Voice Call").click();
  await expect
    .poll(() => reports.some((d) => d.drained), { timeout: 12000 })
    .toBeTruthy();
  expect(opened).toBe(2);
  const rejoin = reports.find((d) => d.continueCache);
  expect(rejoin.continueCache).toMatchObject({
    job,
    voice,
    ratio: 1,
    section: 0,
    gen: 2,
    seq: 1,
    offset: 120000,
  });
  expect(rejoin.cursor.played).toBeGreaterThan(3000);
  expect(rejoin.cursor.played).toBeLessThan(120000);
  expect(reports.find((d) => d.drained).played).toBe(144000);
  const frames = await page.evaluate(() => window.playedFrames);
  const errors = frames
    .slice(1)
    .map(([t, n], i) =>
      Math.abs(t - frames[i][0] - (n - frames[i][1]) / 24000),
    );
  expect(Math.max(...errors)).toBeLessThan(0.02);
  expect(
    reports.filter(
      (d) => d.event === "underrun" || d.event === "overrun" || d.resume,
    ),
  ).toEqual([]);
  await page.getByLabel("End call").click();
});

test("history joins unfinished writing, distinguishes recordings and restarts only on Play again", async ({
  page,
}) => {
  const { DatabaseSync } = await import("node:sqlite");
  await boot();
  const db = new DatabaseSync(join(dir, "katha.sqlite"));
  const messages = [];
  try {
    const plan = JSON.stringify({
      partial: {
        done: 8,
        arc: { movements: Array.from({ length: 9 }, (_, i) => String(i)) },
      },
    });
    db.prepare(
      "INSERT INTO jobs(id,request,status,owner,lease,minutes,continuous,plan) VALUES ('unfinished','Mountain story','writing','fixture',unixepoch()+600,20,1,?)",
    ).run(plan);
    db.prepare(
      "INSERT INTO jobs(id,request,status,minutes,continuous,offset,ratio) VALUES ('done','Old tale','ready',1,1,26400,1.1),('audio','First journey','ready',2,1,0,1)",
    ).run();
    db.exec(
      "INSERT INTO parts(job,n,script,verified,samples,pcm,voice) SELECT 'done',0,'Finished.',1,24000,zeroblob(48000),voice FROM prefs; INSERT INTO parts(job,n,script,verified,samples,pcm,voice) SELECT 'audio',0,'Ready.',1,24000,zeroblob(48000),voice FROM prefs;INSERT INTO parts(job,n,script) VALUES('audio',1,'Ending.')",
    );
    await page.route("**/api", async (route) => {
      if (route.request().postDataJSON().op !== "state")
        return route.continue();
      const response = await route.fetch();
      await route.fulfill({
        response,
        json: { ...(await response.json()), google: true, device: "test" },
      });
    });
    await page.addInitScript(() => {
      navigator.mediaDevices.getUserMedia = async () => {
        const c = new AudioContext();
        await c.resume();
        return c.createMediaStreamDestination().stream;
      };
    });
    await page.routeWebSocket("**/live", (ws) => {
      ws.onMessage((data) => {
        if (typeof data === "string") messages.push(JSON.parse(data));
      });
      ws.send(JSON.stringify({ ready: true, state: "Listening" }));
    });
    await page.goto(url);
    await page.getByRole("button", { name: "History", exact: true }).click();
    const writing = page
      .getByRole("article")
      .filter({ hasText: "Mountain story" });
    await expect(writing).toContainText("8/9 scenes drafted");
    await expect(
      page.getByRole("article").filter({ hasText: "First journey" }),
    ).toContainText("1/2 sections recorded");
    await writing.getByRole("button", { name: "Resume preparation" }).click();
    await expect
      .poll(() => messages.filter((d) => d.resume))
      .toEqual([
        expect.objectContaining({ resume: "unfinished", restart: false }),
      ]);
    await page.getByRole("button", { name: "End call" }).click();
    await page.getByRole("button", { name: "History", exact: true }).click();
    const done = page.getByRole("article").filter({ hasText: "Old tale" });
    await expect(done).toContainText("Finished");
    await done.getByRole("button", { name: "Play again" }).click();
    await expect
      .poll(() => messages.filter((d) => d.resume).at(-1))
      .toMatchObject({ resume: "done", restart: true });
    expect(messages.some((d) => d.text)).toBe(false);
    await page.getByRole("button", { name: "End call" }).click();
  } finally {
    db.exec("DELETE FROM jobs WHERE id IN ('done','audio','unfinished')");
    db.close();
  }
});

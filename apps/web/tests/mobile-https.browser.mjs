// Real Rust gateway, real isolated TLS termination, WebKit phone emulation.
// No provider calls, no production TLS identity and no physical-device claim.
import assert from "node:assert/strict";
import { spawn, execFileSync } from "node:child_process";
import { createServer as httpServer, request as httpRequest } from "node:http";
import { createServer as httpsServer } from "node:https";
import { once } from "node:events";
import { mkdtemp, mkdir, readFile, rm, chmod } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { DatabaseSync } from "node:sqlite";
import { webkit, devices, expect } from "@playwright/test";

const binary = path.resolve(process.env.GOBLINS_TEST_BINARY || "../../target/release/goblinsd");
const hc = process.env.GOBLINS_TEST_HERDR;
assert.ok(hc && path.isAbsolute(hc), "Provide the pinned local Herdr executable");
const root = await mkdtemp(path.join(tmpdir(), "goblins-mobile-https-"));
await chmod(root, 0o700);
const state = path.join(root, "state");
const firstProject = path.join(root, "first");
const secondProject = path.join(root, "second");
for (const dir of [firstProject, secondProject]) {
  await mkdir(dir);
  execFileSync("git", ["init", "-q", dir]);
}
const key = path.join(root, "key.pem"), cert = path.join(root, "cert.pem");
execFileSync("openssl", ["req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1",
  "-subj", "/CN=127.0.0.1", "-addext", "subjectAltName=IP:127.0.0.1",
  "-keyout", key, "-out", cert], { stdio: "ignore" });
const reserved = httpServer();
reserved.listen(0, "127.0.0.1");
await once(reserved, "listening");
const mobilePort = reserved.address().port;
await new Promise(resolve => reserved.close(resolve));
const proxy = httpsServer({ key: await readFile(key), cert: await readFile(cert) }, (req, res) => {
  // Forward only to the separate mobile listener, preserving public Host and
  // Origin. Never forward to the owner controller or log credentials.
  const headers = {...req.headers};
  delete headers.connection;
  delete headers.upgrade;
  const upstream = httpRequest({
    host: "127.0.0.1", port: mobilePort, path: req.url, method: req.method, headers,
  }, reply => {
    res.writeHead(reply.statusCode, reply.headers);
    reply.pipe(res);
  });
  upstream.setTimeout(3000, () => upstream.destroy());
  upstream.on("error", () => {
    if (!res.headersSent) res.writeHead(502, {"Content-Type": "application/json", "Cache-Control": "no-store"});
    res.end('{"error":"test gateway offline"}');
  });
  req.pipe(upstream);
});
proxy.listen(0, "127.0.0.1");
await once(proxy, "listening");
const origin = "https://127.0.0.1:" + proxy.address().port;
let daemon, browser;
const cli = (...args) => JSON.parse(execFileSync(binary, ["--state-dir", state, ...args], {
  encoding: "utf8", timeout: 10000, stdio: ["ignore","pipe","pipe"],
}));
const question = (project, id, prompt) => {
  execFileSync(binary, ["--state-dir", state, "question", "ask", "--file", "-"], {
    input: JSON.stringify({project_id:project, id, prompt, choices:["Proceed","Wait"], recommended:0}),
    timeout: 10000, stdio:["pipe","ignore","pipe"],
  });
};
const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));
async function boot() {
  daemon = spawn(binary, ["--state-dir", state, "serve", "--hc", hc,
    "--mobile-listen", "127.0.0.1:" + mobilePort, "--mobile-origin", origin], {stdio:"ignore"});
  for (let i=0; i<100; i++) {
    if (daemon.exitCode !== null) throw new Error("Controller exited before mobile readiness");
    try { cli("resources"); return; } catch { await sleep(200); }
  }
  throw new Error("Controller startup not confirmed");
}
async function stop() {
  if (daemon && daemon.exitCode === null && daemon.signalCode === null) {
    const exited = once(daemon, "exit");
    daemon.kill("SIGTERM");
    await Promise.race([exited, sleep(10000)]);
    if (daemon.exitCode === null && daemon.signalCode === null) throw new Error("Controller shutdown not confirmed");
  }
}
try {
  await boot();
  cli("project", "add", "--id", "alpha", "--name", "Alpha", "--cwd", firstProject);
  cli("project", "add", "--id", "beta", "--name", "Private Beta", "--cwd", secondProject);
  question("alpha", "choice", "Approve the scoped test?");
  question("beta", "private-choice", "Do not expose this project");
  question("alpha", "unassigned", "Desktop only");
  const database = new DatabaseSync(path.join(state, "state.sqlite3"), { timeout: 5000 });
  try {
    const chat = database.prepare("INSERT INTO harness_chats(id,stored) VALUES(?,?)");
    const asker = database.prepare("INSERT INTO question_sessions_v1(project_id,question_id,chat_id,request_id) VALUES(?,?,?,?)");
    for (const [project, cwd, id] of [["alpha", firstProject, "choice"], ["beta", secondProject, "private-choice"]]) {
      const chatId = "asker-" + project;
      chat.run(chatId, JSON.stringify({
        request_digest: id, instance_id: chatId, created_at_ms: 1, updated_at_ms: 1,
        spec: { id: chatId, kind: "codex", executable: "/bin/true", cwd, options: { sandbox: { mode: "project_readonly" } } },
      }));
      asker.run(project, id, chatId, id);
    }
  } finally {
    database.close();
  }
  const ticket = cli("mobile", "pair", "--label", "WebKit test phone", "--project", "alpha").ticket;
  assert.ok(ticket.code && ticket.device.id);
  browser = await webkit.launch();
  const context = await browser.newContext({...devices["iPhone 13"], ignoreHTTPSErrors:true});
  const page = await context.newPage();
  page.on("dialog", dialog => dialog.accept());
  await page.goto(origin);
  await expect(page.getByText("Device is not paired", {exact:true})).toBeVisible();
  await page.getByLabel("Pairing code").fill(ticket.code);
  await page.getByRole("button", {name:"Pair securely"}).click();
  await expect(page.getByText("Approve the scoped test?", {exact:true})).toBeVisible();
  await expect(page.getByText("Do not expose this project", {exact:true})).toHaveCount(0);
  await expect(page.getByText("Desktop only", {exact:true})).toHaveCount(0);
  await expect(page.getByRole("button", {name:"CEO", exact:true})).toBeHidden();
  const cookie = (await context.cookies()).find(item => item.name === "__Host-goblins-mobile");
  assert.ok(cookie && cookie.secure && cookie.httpOnly && cookie.sameSite === "Strict" && cookie.path === "/");
  const observed = await page.evaluate(async () => {
    const response = await fetch("/api/status", {cache:"no-store"});
    return {status:response.status, data:await response.json()};
  });
  assert.equal(observed.status, 200);
  assert.deepEqual(observed.data.projects.map(project=>project.id), ["alpha"]);
  assert.deepEqual(observed.data.questions.map(question => question.id), ["choice"]);
  assert.ok(!JSON.stringify(observed.data).includes(firstProject));
  assert.ok(!JSON.stringify(observed.data).includes(secondProject));
  const ownerToken = JSON.parse(await readFile(path.join(state, "connection.json"), "utf8")).instance;
  assert.match(ownerToken, /^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$/);
  const askOwnerRoutes = target => target.evaluate(async () => {
    const answers = {};
    for (const [reach, route] of [["phone","/v2/resources"],["denied","/v2/keys"],["unserved","/v2/no-such-route"]]) {
      const response = await fetch(route, {cache:"no-store"});
      answers[reach] = {route, status:response.status, headers:JSON.stringify([...response.headers]), body:await response.text()};
    }
    return answers;
  });
  const assertOnlyRefused = (answer, status) => {
    assert.equal(answer.status, status, answer.route);
    const body = JSON.parse(answer.body);
    assert.deepEqual(Object.keys(body), ["error"], answer.route);
    assert.equal(typeof body.error, "string", answer.route);
    assert.ok(!answer.headers.includes(ownerToken) && !answer.body.includes(ownerToken), answer.route);
  };
  const assertOwnerRoutesClosed = answers => {
    assertOnlyRefused(answers.phone, 401);
    assertOnlyRefused(answers.denied, 403);
    assertOnlyRefused(answers.unserved, 404);
  };
  assertOwnerRoutesClosed(await askOwnerRoutes(page));
  const outsider = await browser.newContext({...devices["iPhone 13"], ignoreHTTPSErrors:true});
  const unpaired = await outsider.newPage();
  await unpaired.goto(origin);
  const reused = await unpaired.evaluate(async code => (await fetch("/api/pair", {
    method:"POST",headers:{"Content-Type":"application/json"},body:JSON.stringify({code}),
  })).status, ticket.code);
  assert.equal(reused, 401);
  assertOwnerRoutesClosed(await askOwnerRoutes(unpaired));
  await outsider.close();
  if (process.env.GOBLINS_SCREENSHOT_DIR) {
    await mkdir(process.env.GOBLINS_SCREENSHOT_DIR,{recursive:true});
    await page.screenshot({path:path.join(process.env.GOBLINS_SCREENSHOT_DIR,"goblins-phone-real-gateway.png"),fullPage:true});
  }
  await page.getByRole("button", {name:"Proceed (recommended)"}).click();
  await expect(page.getByText("No pending owner questions", {exact:false})).toBeVisible();
  const recorded = cli("question","list").questions.find(q=>q.project_id==="alpha" && q.id==="choice");
  assert.deepEqual(recorded.answer, {kind:"choice",index:0});
  assert.ok(!cli("question","list").questions.find(q=>q.project_id==="beta" && q.id==="private-choice").answer);
  await stop();
  await page.getByRole("button",{name:"Refresh",exact:true}).click();
  await expect(page.getByText("Controller unavailable",{exact:true})).toBeVisible();
  await expect(page.getByText("No pending owner questions",{exact:false})).toHaveCount(0);
  await boot();
  await page.reload();
  await expect(page.getByText("Connected to your controller",{exact:true})).toBeVisible();
  await expect(page.getByText("No pending owner questions",{exact:false})).toBeVisible();
  assert.ok(await page.evaluate(()=>document.documentElement.scrollWidth<=window.innerWidth));
  cli("mobile","revoke",ticket.device.id);
  await page.getByRole("button",{name:"Refresh",exact:true}).click();
  await expect(page.getByText("Device is not paired",{exact:true})).toBeVisible();
  await expect(page.getByText("No pending owner questions",{exact:false})).toHaveCount(0);
  console.log("PASS: real Rust mobile gateway, isolated HTTPS proxy, WebKit iPhone emulation, one-time pairing, scoped decisions, durable restart, offline clearing and revocation.");
} finally {
  await browser?.close();
  try { await stop(); } finally {
    proxy.closeAllConnections();
    await new Promise(resolve=>proxy.close(resolve));
    await rm(root,{recursive:true,force:true});
  }
}

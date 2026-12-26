// A service for live tests (stopping and restarting a process). Plain Node, no packages.
//   PORT          port to listen on
//   PANEL_URL     where it reports: at start `POST /hello` and `POST /hold` (left waiting), then `POST /beat` every
//                 BEAT_MS (default 300) with { pid }
//   STATE_FILE    every start appends `start PID`, a child `child PID`, a graceful stop `stop PID`
//   CHILD         "1": spawns a child process that only sleeps (in the same process group)
//   READY_DELAY_AGAIN  when STATE_FILE already existed (a restart): GET /health answers 503 for this many ms
//   EXIT_AFTER    when STATE_FILE did not exist yet (the first start): exits with status 3 after this many ms
//   GET /health · GET /state → { pid } · SIGTERM: says so, writes `stop PID`, exits 0
import http from "node:http";
import { appendFileSync, existsSync } from "node:fs";
import { spawn } from "node:child_process";

const started = Date.now();
const again = Boolean(process.env.STATE_FILE) && existsSync(process.env.STATE_FILE);
const note = (line) => { if (process.env.STATE_FILE) appendFileSync(process.env.STATE_FILE, `${line}\n`); };
const panel = process.env.PANEL_URL;
const post = (path, body, ms) => panel
  ? fetch(`${panel}${path}`, { method: "POST", headers: { "content-type": "application/json" },
      body: JSON.stringify(body), signal: AbortSignal.timeout(ms) }).catch(() => {})
  : Promise.resolve();

note(`start ${process.pid}`);
console.log(`service started pid=${process.pid}`);
if (process.env.CHILD === "1") {
  const child = spawn(process.execPath, ["-e", "setInterval(() => {}, 1000)"], { stdio: "ignore" });
  note(`child ${child.pid}`);
  console.log(`child ${child.pid}`);
}
if (process.env.EXIT_AFTER && !again) {
  setTimeout(() => { console.log("service ends by itself"); process.exit(3); }, Number(process.env.EXIT_AFTER));
}
process.on("SIGTERM", () => {
  console.log(`service stopping pid=${process.pid}`);
  note(`stop ${process.pid}`);
  process.exit(0);
});

const send = (res, status, body) => {
  res.writeHead(status, { "content-type": "application/json" });
  res.end(JSON.stringify(body));
};
http.createServer((req, res) => {
  req.resume();
  if (req.url === "/health") {
    const ready = !again || Date.now() - started >= Number(process.env.READY_DELAY_AGAIN ?? 0);
    return send(res, ready ? 200 : 503, { ready });
  }
  if (req.url === "/state") return send(res, 200, { pid: process.pid });
  send(res, 404, { error: "not found" });
}).listen(Number(process.env.PORT), "127.0.0.1", () => {
  console.log(`service listening on ${process.env.PORT}`);
  post("/hello", { pid: process.pid }, 2000);
  post("/hold", { pid: process.pid }, 60000);
  setInterval(() => post("/beat", { pid: process.pid }, 1000), Number(process.env.BEAT_MS ?? 300));
});

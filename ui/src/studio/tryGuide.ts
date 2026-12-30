// node tryGuide.ts <folder>: runs the guide's examples in the built page, in a headless Edge or Chrome,
// so that the guide cannot say what is no longer so. `cargo xtask studio --test` builds and does this.

import { spawn } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { tmpdir } from "node:os";
import { extname, join, normalize } from "node:path";
import { everything, manual } from "./guide.ts";
import "./loadGuides.ts";

const BROWSERS = [
  process.env.TERN_BROWSER ?? "",
  "C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe",
  "C:/Program Files/Google/Chrome/Application/chrome.exe",
  "/usr/bin/google-chrome",
  "/usr/bin/chromium",
  "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
];
const TYPES: Record<string, string> = {
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript",
  ".css": "text/css",
  ".wasm": "application/wasm",
  ".txt": "text/plain; charset=utf-8",
};
const PATIENCE_MS = 60_000;

const folder = process.argv[2]!;
const server = createServer((request, response) => {
  const path = decodeURIComponent(new URL(request.url!, "http://x").pathname);
  const file = join(folder, normalize(path.endsWith("/") ? `${path}index.html` : path));
  const found = existsSync(file);
  response.writeHead(found ? 200 : 404, { "content-type": TYPES[extname(file)] ?? "" });
  response.end(found ? readFileSync(file) : "");
});
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
const address = `http://127.0.0.1:${(server.address() as AddressInfo).port}/`;

const program = BROWSERS.find((path) => path && existsSync(path));
if (!program) throw new Error("no Edge or Chrome found: set TERN_BROWSER to where one is");
const profile = mkdtempSync(join(tmpdir(), "tern-guide-"));
const flags = ["--headless=new", "--remote-debugging-port=0", `--user-data-dir=${profile}`];
const browser = spawn(program, [...flags, "--no-first-run", "--mute-audio", "about:blank"], {
  stdio: ["ignore", "ignore", "pipe"],
});
const overdue = setTimeout(() => {
  console.error("the browser took too long");
  browser.kill();
  process.exit(1);
}, PATIENCE_MS);

/** It says where to reach it once it has started. */
const debug = await new Promise<string>((resolve) => {
  let text = "";
  browser.stderr.on("data", (more: Buffer) => {
    text += String(more);
    const [, host] = /ws:\/\/([^/]+)\//.exec(text) ?? [];
    if (host) resolve(host);
  });
});
type Tab = { type: string; webSocketDebuggerUrl: string };
const tabs = (await (await fetch(`http://${debug}/json`)).json()) as Tab[];
const link = new WebSocket(tabs.find((t) => t.type === "page")!.webSocketDebuggerUrl);
await new Promise((resolve) => (link.onopen = resolve));

type Reply = {
  id?: number;
  method?: string;
  params?: { entry?: { level: string; text: string }; args?: { value?: string }[] };
  result: {
    result?: { value?: unknown };
    exceptionDetails?: { exception?: { description?: string } };
  };
};
const waiting = new Map<number, (reply: Reply) => void>();
const logged: string[] = [];
const wrong: string[] = [];
link.onmessage = ({ data }) => {
  const reply = JSON.parse(String(data)) as Reply;
  if (reply.id) waiting.get(reply.id)?.(reply);
  if (reply.method === "Runtime.consoleAPICalled") logged.push(reply.params?.args?.[0]?.value ?? "");
  if (reply.method === "Runtime.exceptionThrown") wrong.push("an error in the page");
  const entry = reply.method === "Log.entryAdded" ? reply.params?.entry : undefined;
  if (entry?.level === "error") wrong.push(`the page logs: ${entry.text}`);
};
let sent = 0;
const send = (method: string, params: object = {}) =>
  new Promise<Reply>((resolve) => {
    sent += 1;
    waiting.set(sent, resolve);
    link.send(JSON.stringify({ id: sent, method, params }));
  });
async function run(expression: string): Promise<unknown> {
  const how = { awaitPromise: true, returnByValue: true };
  const { result } = await send("Runtime.evaluate", { expression, ...how });
  if (!result.exceptionDetails) return result.result?.value;
  throw new Error(result.exceptionDetails.exception?.description ?? "it failed");
}
/** Notes what goes wrong, and goes on. */
async function attempt(what: string, act: () => Promise<unknown>) {
  try {
    const bad = await act();
    console.log(bad ? `FAIL ${what}: ${bad}` : `ok   ${what}`);
    if (bad) wrong.push(what);
  } catch (error) {
    console.log(`FAIL ${what}: ${error instanceof Error ? error.message : String(error)}`);
    wrong.push(what);
  }
}

async function open(path: string) {
  await send("Page.navigate", { url: address + path });
  for (;;) {
    const at = await run("document.readyState === 'complete' ? location.pathname : ''").catch(() => "");
    if (at === `/${path}`) return;
    await new Promise((resolve) => setTimeout(resolve, 50));
  }
}

for (const domain of ["Runtime", "Page", "Log"]) await send(`${domain}.enable`);
await send("Browser.setDownloadBehavior", { behavior: "allow", downloadPath: profile });

await open("studio/");
await attempt("a program is told in the title", async () => {
  const title = await run("document.title");
  return title === "Tern Studio (agents: run tern.help())" ? "" : title;
});
await attempt("the page says it can be used from the console", async () =>
  logged.some((line) => line.includes("tern.help()")) ? "" : JSON.stringify(logged),
);
await attempt("the link to the guide leads to it", async () => {
  const link = `[...document.querySelectorAll("a")].find((a) => a.href.endsWith("/llms.txt"))`;
  await run(`(async () => { await tern.song(); while (!${link}) await new Promise((r) => setTimeout(r, 50)) })()`);
  const got = await run(`fetch(${link}.href).then((r) => r.text())`);
  return got === manual() ? "" : "it is not what guide.ts says";
});

/** Fills the page's input for references with a second of a tone, as playwright-cli would. */
async function handOver(name: string) {
  const [rate, path] = [48_000, join(profile, name)];
  const wav = Buffer.alloc(44 + rate * 2);
  wav.write("RIFF\0\0\0\0WAVEfmt ", "latin1");
  wav.writeUInt32LE(36 + rate * 2, 4);
  wav.writeUInt32LE(16, 16);
  // PCM, on one channel, with two bytes to a sample.
  for (const [at, value] of [[20, 1], [22, 1], [32, 2], [34, 16]] as const) wav.writeUInt16LE(value, at);
  wav.writeUInt32LE(rate, 24);
  wav.writeUInt32LE(rate * 2, 28);
  wav.write("data", 36);
  wav.writeUInt32LE(rate * 2, 40);
  for (let i = 0; i < rate; i += 1) {
    const wave = Math.sin((2 * Math.PI * 440 * i) / rate) * Math.exp((-5 * i) / rate);
    wav.writeInt16LE(Math.round(20_000 * wave), 44 + 2 * i);
  }
  writeFileSync(path, wav);
  const expression = `document.querySelector("#reference-file")`;
  const { result } = (await send("Runtime.evaluate", { expression })) as unknown as {
    result: { result: { objectId: string } };
  };
  await send("DOM.setFileInputFiles", { files: [path], objectId: result.result.objectId });
}

for (const [topic, text] of everything()) {
  const lines = text.split("\n").filter((line) => /^ {2}(await|const) /.test(line));
  if (!lines.length) continue;
  if (topic === "reference") await handOver("loop.wav");
  await attempt(`the ${lines.length} examples of help(${topic && `"${topic}"`})`, async () => {
    // Each by itself, and an error names the line.
    const steps = lines.map((line) => `at = ${JSON.stringify(line.trim())};\n${line}\n`).join("");
    await run(`(async () => {
      let at = "";
      await tern.newSong(${JSON.stringify(`Guide ${topic}`)});
      try { ${steps} } catch (error) { throw new Error(at + ": " + error.message) }
    })()`);
  });
}

await attempt("every command is in the guide, and none that there is not", async () => {
  const [, page = "", track = "", reference = ""] =
    /\nSong:([^]*?)\nA track:([^]*?)\nA reference:([^]*?)\n\nMore:/.exec(everything()[0]![1])!;
  const listed = (part: string) => [...new Set([...part.matchAll(/(\w+)\(/g)].map((m) => m[1]!))].sort();
  const there = (await run(`(async () => {
    const track = Object.getPrototypeOf(await tern.addTrack());
    const names = (of) => Object.getOwnPropertyNames(of).filter((n) => n !== "constructor").sort();
    const reference = Object.getPrototypeOf(await tern.reference("loop.wav"));
    return [names(tern), names(track), names(reference)];
  })()`)) as string[][];
  const says = [listed(page), listed(track), listed(reference)];
  return JSON.stringify(says) === JSON.stringify(there) ? "" : `${JSON.stringify(says)} is not ${JSON.stringify(there)}`;
});

await open("");
await attempt("the synth's own page points here", async () => {
  const title = String(await run("document.title"));
  return title.includes("./studio/") && logged.some((line) => line.includes("./llms.txt")) ? "" : title;
});

clearTimeout(overdue);
// It may be gone before it can answer.
const gone = new Promise((resolve) => browser.once("exit", resolve));
void send("Browser.close");
await Promise.race([gone, new Promise((resolve) => setTimeout(resolve, 5000))]);
browser.kill();
// The synth's own page asks for an icon that there is not.
const errors = wrong.filter((line) => !line.includes("404"));
if (errors.length) {
  console.error(errors.join("\n"));
  process.exit(1);
}
process.exit(0);

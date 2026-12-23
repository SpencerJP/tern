const $ = (id) => document.getElementById(id);

const bytes = await (await fetch("tern.wasm")).arrayBuffer();
const module = await WebAssembly.compile(bytes.slice(0));
const names = await (await fetch("presets.json")).json();
const patches = await Promise.all(
  names.map(async (name) => ({
    name,
    bytes: new Uint8Array(await (await fetch(`presets/${encodeURIComponent(name)}.json`)).arrayBuffer()),
  })),
);
for (const name of names) $("preset").add(new Option(name));

const percent = (load) => {
  const grade = load < 0.5 ? "ok" : load < 1 ? "tight" : "over";
  return `<td class="${grade}">${Math.round(load * 100)}%</td>`;
};

$("run").onclick = () => {
  $("run").disabled = true;
  $("results").innerHTML = "";
  const worker = new Worker("bench.js", { type: "module" });
  worker.onerror = (e) => {
    $("status").textContent = `The test failed: ${e.message}`;
    $("run").disabled = false;
  };
  worker.onmessage = ({ data }) => {
    if (data.status) return void ($("status").textContent = data.status);
    const { all, sweep } = data.done;
    const summary = [
      navigator.userAgent,
      `${navigator.hardwareConcurrency} cores`,
      `8 notes, heaviest: ${all.slice(0, 5).map((r) => `${r.name} ${Math.round(r.load * 100)}%`).join(", ")}`,
      ...sweep.map((s) => `${s.name}: ${s.loads.map((l) => `${l.voices}=${Math.round(l.load * 100)}%`).join(" ")}`),
    ].join("\n");
    $("results").innerHTML = `
      <h2>More notes at once</h2>
      <table><tr><th>Notes</th>${sweep.map((s) => `<th>${s.name}</th>`).join("")}</tr>
      ${sweep[0].loads.map((l, i) => `<tr><td>${l.voices}</td>${sweep.map((s) => percent(s.loads[i].load)).join("")}</tr>`).join("")}
      </table>
      <h2>Every preset, 8 notes</h2>
      <table>${all.map((r) => `<tr><td>${r.name}</td>${percent(r.load)}</tr>`).join("")}</table>
      <h2>To copy</h2><pre></pre>`;
    $("results").querySelector("pre").textContent = summary;
    $("status").textContent = "Done.";
    $("run").disabled = false;
    worker.terminate();
  };
  worker.postMessage({ module, patches });
};

// Live sound. Browsers only give an audio worklet to https pages and localhost.
let context;
let node;
let starting;
let held = [];

const say = (text) => ($("live").textContent = text);

async function start() {
  context = new AudioContext({ latencyHint: "interactive" });
  // Asked for at once, while the browser still counts this as the person's tap.
  const resumed = context.resume();
  await context.audioWorklet.addModule("worklet.js");
  node = new AudioWorkletNode(context, "tern", {
    outputChannelCount: [2],
    processorOptions: { bytes },
  });
  node.onprocessorerror = () => say("The audio thread stopped with an error.");
  node.port.onmessage = ({ data }) => (data.error ? say(data.error) : report());
  node.connect(context.destination);
  load();
  await resumed;
  report();
}

function report() {
  const ms = (seconds) => (seconds === undefined ? "?" : Math.round(seconds * 1000));
  say(
    `Audio ${context.state}, ${context.sampleRate} Hz. Reported delay: ` +
      `${ms(context.baseLatency)} ms base, ${ms(context.outputLatency)} ms output.`,
  );
}

// Everything that plays goes through here, so the first tap starts the sound.
async function send(message) {
  try {
    starting ??= start();
    await starting;
    if (context.state !== "running") await context.resume();
    node.port.postMessage(message);
  } catch (e) {
    say(`Live sound failed: ${e}`);
  }
}

const load = () => {
  held = [];
  $("play").textContent = "Hold notes";
  node.port.postMessage({ patch: patches[$("preset").selectedIndex].bytes });
};
$("preset").onchange = () => node && load();

$("play").onclick = () => {
  if (held.length) {
    send({ off: held });
    held = [];
  } else {
    held = Array.from({ length: Number($("count").value) }, (_, i) => 36 + ((i * 7) % 60));
    send({ on: held });
  }
  $("play").textContent = held.length ? "Let go" : "Hold notes";
};

// One octave of white keys, a finger each.
for (const [note, name] of [[60, "C"], [62, "D"], [64, "E"], [65, "F"], [67, "G"], [69, "A"], [71, "B"], [72, "C"]]) {
  const key = document.createElement("button");
  key.setAttribute("aria-label", name);
  let down = false;
  const set = (now) => {
    if (now === down) return;
    down = now;
    key.classList.toggle("down", now);
    send(now ? { on: [note] } : { off: [note] });
  };
  key.onpointerdown = () => set(true);
  for (const event of ["pointerup", "pointercancel", "pointerleave", "blur"]) {
    key.addEventListener(event, () => set(false));
  }
  $("keys").append(key);
}

if (!window.isSecureContext) {
  $("listen").innerHTML =
    "<p>Live sound needs an https page, and this one comes over your local network. The test above still works.</p>";
}

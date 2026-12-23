const $ = (id) => document.getElementById(id);

const module = await WebAssembly.compile(await (await fetch("tern.wasm")).arrayBuffer());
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
let node;
let held = [];

async function synth() {
  if (!node) {
    const context = new AudioContext({ latencyHint: "interactive" });
    await context.audioWorklet.addModule("worklet.js");
    node = new AudioWorkletNode(context, "tern", {
      outputChannelCount: [2],
      processorOptions: { module },
    });
    node.connect(context.destination);
    await context.resume();
    const ms = Math.round(((context.baseLatency || 0) + (context.outputLatency || 0)) * 1000);
    $("live").textContent = `${context.sampleRate} Hz. The browser reports about ${ms} ms of output delay.`;
    load();
  }
  return node;
}

const load = () => {
  held = [];
  node.port.postMessage({ patch: patches[$("preset").selectedIndex].bytes });
};
$("preset").onchange = () => node && load();

$("play").onclick = async () => {
  const to = await synth();
  if (held.length) {
    to.port.postMessage({ off: held });
    held = [];
  } else {
    held = Array.from({ length: Number($("count").value) }, (_, i) => 36 + ((i * 7) % 60));
    to.port.postMessage({ on: held });
  }
  $("play").textContent = held.length ? "Let go" : "Hold notes";
};

$("tap").onpointerdown = async () => (await synth()).port.postMessage({ on: [60] });
for (const event of ["pointerup", "pointercancel", "pointerleave"]) {
  $("tap").addEventListener(event, () => node?.port.postMessage({ off: [60] }));
}

if (!window.isSecureContext) {
  $("listen").innerHTML =
    "<p>Live sound needs an https page, and this one comes over your local network. The test above still works.</p>";
}

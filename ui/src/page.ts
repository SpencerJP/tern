// The synth inside this page, for the web build. It looks enough like a WebSocket to take one's
// place, and it carries the same messages. It also keeps what the synth wants kept between visits.
// See web/app/worklet.js.

import { openStorage, type Storage } from "./storage";

type FromWorklet = { kind: "messages" | "sound" | "presets"; bytes: Uint8Array };

export class PageSocket {
  /** As `WebSocket.readyState`: 0 until the synth has started, then 1. */
  readyState: number = WebSocket.CONNECTING;
  onopen: (() => void) | null = null;
  onmessage: ((event: { data: string }) => void) | null = null;
  onclose: (() => void) | null = null;

  #context: AudioContext | undefined;
  #node: AudioWorkletNode | undefined;
  #storage: Storage | undefined;
  #button = document.createElement("button");
  #encoder = new TextEncoder();
  #decoder = new TextDecoder();

  constructor() {
    // Browsers only start sound when asked by a tap or a click.
    this.#button.className = "start";
    this.#button.type = "button";
    this.#button.textContent = "Tap to start";
    this.#button.onclick = () => {
      this.#button.disabled = true;
      this.#button.textContent = "Starting…";
      this.#start().catch((e: unknown) => {
        this.#button.textContent = `Could not start: ${e instanceof Error ? e.message : String(e)}`;
      });
    };
    document.body.append(this.#button);
  }

  async #start() {
    const context = new AudioContext({ latencyHint: "interactive" });
    this.#context = context;
    // Before any waiting, while the browser still counts this as part of the tap.
    const resumed = context.resume();
    if (!context.audioWorklet) throw new Error("this needs an https address");
    await context.audioWorklet.addModule("./worklet.js");
    const response = await fetch("./tern.wasm");
    if (!response.ok) throw new Error(`the synth is missing (${response.status})`);
    let lost = "";
    this.#storage = await openStorage().catch((e: unknown) => {
      lost = `this browser will not keep anything: ${e instanceof Error ? e.message : String(e)}`;
      return undefined;
    });
    const saved = await this.#storage?.read();
    const node = new AudioWorkletNode(context, "tern", {
      numberOfInputs: 0,
      outputChannelCount: [2],
      processorOptions: {
        bytes: await response.arrayBuffer(),
        presets: (saved?.presets ?? []).map((pair) => pair.map((s) => this.#encoder.encode(s))),
        sound: saved?.sound === undefined ? undefined : this.#encoder.encode(saved.sound),
      },
    });
    node.onprocessorerror = () => this.#fail();
    node.port.onmessage = ({ data }: MessageEvent<FromWorklet>) => this.#take(data);
    node.connect(context.destination);
    await resumed;
    // A phone stops the sound when the page is left; the next touch brings it back.
    document.addEventListener("pointerdown", () => void context.resume(), { capture: true });
    this.#node = node;
    this.#button.remove();
    document.addEventListener("visibilitychange", () => {
      if (document.visibilityState === "hidden") node.port.postMessage("flush");
    });
    this.readyState = WebSocket.OPEN;
    this.onopen?.();
    if (lost) this.#complain(lost);
  }

  #take({ kind, bytes }: FromWorklet) {
    const text = this.#decoder.decode(bytes);
    if (kind === "messages") {
      for (const line of text.split("\n")) if (line) this.onmessage?.({ data: line });
      return;
    }
    const kept =
      kind === "sound"
        ? this.#storage?.keepSound(text)
        : this.#storage?.keepPresets(JSON.parse(text) as [string, string | null][]);
    kept?.catch(() => this.#complain("could not save; the browser's storage may be full"));
  }

  #fail() {
    this.#complain("the synth stopped; reload the page");
  }

  #complain(message: string) {
    this.onmessage?.({ data: JSON.stringify({ type: "error", seq: 0, message }) });
  }

  send(text: string) {
    this.#node?.port.postMessage(this.#encoder.encode(text));
  }

  close() {
    this.#button.remove();
    void this.#context?.close();
    this.onclose?.();
  }
}

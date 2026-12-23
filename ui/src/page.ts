// The synth inside this page, for the web build. It looks enough like a WebSocket to take one's
// place, and it carries the same messages. See web/app/worklet.js.

export class PageSocket {
  /** As `WebSocket.readyState`: 0 until the synth has started, then 1. */
  readyState: number = WebSocket.CONNECTING;
  onopen: (() => void) | null = null;
  onmessage: ((event: { data: string }) => void) | null = null;
  onclose: (() => void) | null = null;

  #context: AudioContext | undefined;
  #node: AudioWorkletNode | undefined;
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
    const node = new AudioWorkletNode(context, "tern", {
      numberOfInputs: 0,
      outputChannelCount: [2],
      processorOptions: { bytes: await response.arrayBuffer() },
    });
    node.onprocessorerror = () => this.#fail();
    node.port.onmessage = ({ data }: MessageEvent<Uint8Array>) => {
      for (const line of this.#decoder.decode(data).split("\n")) {
        if (line) this.onmessage?.({ data: line });
      }
    };
    node.connect(context.destination);
    await resumed;
    // A phone stops the sound when the page is left; the next touch brings it back.
    document.addEventListener("pointerdown", () => void context.resume(), { capture: true });
    this.#node = node;
    this.#button.remove();
    this.readyState = WebSocket.OPEN;
    this.onopen?.();
  }

  #fail() {
    const message = "the synth stopped; reload the page";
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

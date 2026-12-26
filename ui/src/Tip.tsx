// Explanations of the controls. A mouse rests on one; a finger holds it, or taps its name.

import {
  type MouseEvent,
  type PointerEvent as ReactPointerEvent,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";

type Tip = { at: Element; title: string; text: string; how: string | undefined };

let tip: Tip | null = null;
const listeners = new Set<() => void>();
function show(next: Tip | null) {
  if (next === tip) return;
  tip = next;
  for (const listener of listeners) listener();
}
const subscribe = (listener: () => void) => {
  listeners.add(listener);
  return () => void listeners.delete(listener);
};

/** A mouse resting this long, or a finger held this long, asks. */
const REST = 450;
const HOLD = 500;
/** A finger that travels further than this is turning or scrolling, not asking. */
export const STILL = 6;

type Words = { title: string; text: string | undefined; how?: { mouse: string; touch: string } };

/** Handlers for a control to be explained. Spread them on its outermost element. `held` is called
 * when a finger has held it long enough, to call off whatever the press had begun. */
export function useTip({ title, text, how }: Words, held?: () => void) {
  const timer = useRef(0);
  const press = useRef<{ x: number; y: number } | null>(null);
  const asked = useRef(false);
  const element = useRef<Element | null>(null);
  const cancel = () => clearTimeout(timer.current);
  const open = (at: Element, touch: boolean) => {
    element.current = at;
    if (text) show({ at, title, text, how: touch ? how?.touch : how?.mouse });
  };
  const close = () => {
    cancel();
    if (tip && tip.at === element.current) show(null);
  };
  useEffect(() => close, []);
  return {
    onPointerEnter: (e: ReactPointerEvent) => {
      if (e.pointerType !== "mouse" || e.buttons) return;
      const at = e.currentTarget;
      cancel();
      timer.current = window.setTimeout(() => open(at, false), REST);
    },
    onPointerLeave: (e: ReactPointerEvent) => {
      if (e.pointerType === "mouse") close();
    },
    onPointerDownCapture: (e: ReactPointerEvent) => {
      close();
      asked.current = false;
      if (e.pointerType === "mouse") return;
      const at = e.currentTarget;
      press.current = { x: e.clientX, y: e.clientY };
      timer.current = window.setTimeout(() => {
        asked.current = true;
        held?.();
        open(at, true);
      }, HOLD);
    },
    onPointerMoveCapture: (e: ReactPointerEvent) => {
      const from = press.current;
      if (e.pointerType === "mouse" || !from) return;
      if (Math.hypot(e.clientX - from.x, e.clientY - from.y) > STILL) cancel();
    },
    onPointerUpCapture: (e: ReactPointerEvent) => {
      if (e.pointerType !== "mouse") cancel();
      press.current = null;
    },
    onPointerCancelCapture: () => {
      cancel();
      press.current = null;
    },
    // A finger held to ask must not also press the button when it lifts.
    onClickCapture: (e: MouseEvent) => {
      if (!asked.current) return;
      asked.current = false;
      e.preventDefault();
      e.stopPropagation();
    },
    onContextMenu: (e: MouseEvent) => {
      if (press.current || asked.current) e.preventDefault();
    },
    /** Explains at once, as for a tap on a name. */
    ask: (at: Element) => open(at, true),
  };
}

/** The one explanation on screen. */
export function Tips() {
  const shown = useSyncExternalStore(subscribe, () => tip);
  const box = useRef<HTMLDivElement>(null);
  const [place, setPlace] = useState({ left: 0, top: 0 });

  useLayoutEffect(() => {
    const element = box.current;
    if (!shown || !element) return;
    const at = shown.at.getBoundingClientRect();
    const { offsetWidth: width, offsetHeight: height } = element;
    const left = Math.max(8, Math.min(window.innerWidth - width - 8, at.left + (at.width - width) / 2));
    // Above if it fits, so that a finger does not cover it.
    const above = at.top - height - 8;
    const top = above >= 8 ? above : Math.min(window.innerHeight - height - 8, at.bottom + 8);
    setPlace({ left, top });
  }, [shown]);

  useEffect(() => {
    if (!shown) return;
    const away = () => show(null);
    const key = (e: KeyboardEvent) => e.key === "Escape" && away();
    window.addEventListener("pointerdown", away, true);
    window.addEventListener("scroll", away, true);
    window.addEventListener("keydown", key);
    return () => {
      window.removeEventListener("pointerdown", away, true);
      window.removeEventListener("scroll", away, true);
      window.removeEventListener("keydown", key);
    };
  }, [shown]);

  return (
    shown && (
      <div ref={box} className="tip" role="tooltip" style={place}>
        <strong>{shown.title}</strong>
        <p>{shown.text}</p>
        {shown.how && <small>{shown.how}</small>}
      </div>
    )
  );
}

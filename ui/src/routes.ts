import { type Route, setRoutes, store } from "./connection";

export const MAX_ROUTES = 64;

/** One colour for each kind of source. */
export function colour(source: string) {
  if (source.startsWith("env")) return "var(--env)";
  if (source.startsWith("lfo")) return "var(--lfo)";
  if (source.startsWith("macro")) return "var(--macro)";
  return "var(--played)";
}

export function connectRoute(src: string, dst: string) {
  const { routes } = store.get();
  if (routes.length >= MAX_ROUTES || routes.some((r) => r.src === src && r.dst === dst)) return;
  setRoutes([...routes, { src, dst, amount: 0.25, bipolar: false, via: null }]);
}

export function changeRoute(index: number, part: Partial<Route>) {
  setRoutes(store.get().routes.map((r, i) => (i === index ? { ...r, ...part } : r)));
}

export function removeRoute(index: number) {
  setRoutes(store.get().routes.filter((_, i) => i !== index));
}

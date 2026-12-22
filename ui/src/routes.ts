import { type Route, setRoutes, store } from "./connection";

export const MAX_ROUTES = 64;

/** One colour for each kind of source. */
export function colour(source: string) {
  if (source.startsWith("env")) return "#6fd6ac";
  if (source.startsWith("lfo")) return "#74b4ff";
  if (source.startsWith("macro")) return "#d39cff";
  return "#ff9c9c";
}

export function connectRoute(src: string, dst: string) {
  const { routes } = store.get();
  if (routes.length >= MAX_ROUTES || routes.some((r) => r.src === src && r.dst === dst)) return;
  setRoutes([...routes, { src, dst, amount: 0.25, bipolar: false, via: null }]);
}

export function changeRoute(route: Route, part: Partial<Route>) {
  const same = (r: Route) => r.src === route.src && r.dst === route.dst;
  setRoutes(store.get().routes.map((r) => (same(r) ? { ...r, ...part } : r)));
}

export function removeRoute(route: Route) {
  const same = (r: Route) => r.src === route.src && r.dst === route.dst;
  setRoutes(store.get().routes.filter((r) => !same(r)));
}

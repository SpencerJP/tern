/** Bends 0..1 progress as the synth does. `amount` is -1 to 1; above 0 starts slowly. */
export function bend(t: number, amount: number) {
  const k = amount * 6;
  return Math.abs(k) < 0.01 ? t : Math.expm1(k * t) / Math.expm1(k);
}

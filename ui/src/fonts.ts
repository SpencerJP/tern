// A canvas does not draw itself again when a font arrives, so the pages wait for these first.
export const fontsReady = Promise.all(
  [400, 500, 600, 700].map((weight) => document.fonts.load(`${weight} 12px "IBM Plex Sans"`)),
).catch(() => {});

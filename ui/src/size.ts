import { type RefObject, useLayoutEffect, useState } from "react";

/** An element's size on the page, kept up to date, so that drawings can fill it without stretching. */
export function useSize(ref: RefObject<Element | null>, width: number, height: number) {
  const [size, setSize] = useState({ width, height });
  useLayoutEffect(() => {
    const element = ref.current;
    if (!element) return;
    const measure = () => {
      const box = element.getBoundingClientRect();
      if (box.width && box.height) setSize({ width: box.width, height: box.height });
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, [ref]);
  return size;
}

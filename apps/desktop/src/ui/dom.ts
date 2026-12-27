// DOM helpers the windows share: layout writes after a resize, and motion.

// Layout writes run in the next frame, outside ResizeObserver delivery.
// Several changed children in one delivery need only one layout pass.
export function frameResize(update: () => void): ResizeObserver {
  let frame: number | null = null;
  const watch = new ResizeObserver(() => {
    if (frame !== null) return;
    frame = requestAnimationFrame(() => {
      frame = null;
      update();
    });
  });
  return {
    observe: (target, options) => watch.observe(target, options),
    unobserve: target => watch.unobserve(target),
    disconnect: () => {
      watch.disconnect();
      if (frame !== null) cancelAnimationFrame(frame);
      frame = null;
    },
  };
}

/// Whether the user asked the system for less motion.
export const reducedMotion = () => matchMedia("(prefers-reduced-motion: reduce)").matches;

const FADE_MS = 160;

/// Fades in something that just arrived. It runs once, unlike a CSS
/// animation, which plays again each time its chat is put back in the page.
/// It moves nothing, so Reduce motion keeps it.
export function fadeIn(el: HTMLElement) {
  // Test pages without a renderer have no animations.
  el.animate?.({ opacity: [0, 1] }, { duration: FADE_MS, easing: "ease-out" });
}

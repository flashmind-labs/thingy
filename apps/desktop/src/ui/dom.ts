// DOM helpers the windows share: motion.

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

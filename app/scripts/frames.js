// Dans les cadres d'une autre adresse (bande-annonce YouTube) : la page ne voit ni leurs touches
// ni la souris. On lui signale juste le plein écran et le bord haut ; start.js décide.
(() => {
  if (window.top === window || window.__medflixFrame) return;
  window.__medflixFrame = true;
  const SITE = "https://medflix.ranafoutz.workers.dev";
  const tell = (medflix) => window.top.postMessage({ medflix }, SITE);
  window.addEventListener("keydown", (event) => {
    if (event.key !== "F11" && !(event.key === "Enter" && event.altKey)) return;
    event.preventDefault();
    event.stopImmediatePropagation();
    if (!event.repeat) tell("fullscreen");
  }, true);
  window.addEventListener("mousemove", (event) => {
    if (event.clientY <= 4) tell("top");
  }, { capture: true, passive: true });
})();

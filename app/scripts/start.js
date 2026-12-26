// Ajouts du logiciel PC au site Medflix. Exécuté au début de chaque page, avant le site.
(() => {
  const SITE = "https://medflix.ranafoutz.workers.dev";
  if (window.location.origin !== SITE || window.__medflixStart) return;
  window.__medflixStart = true;

  const call = (cmd, args = {}) => {
    try {
      return window.__TAURI_INTERNALS__.invoke(cmd, args).catch(() => {});
    } catch {
      return Promise.resolve();
    }
  };

  // À chaque lancement, oublie le dernier profil AVANT que le site démarre : « Qui regarde ? » s'affiche.
  // Le repère de session disparaît à la fermeture ; un simple rechargement (F5) garde le profil choisi.
  try {
    if (!window.sessionStorage.getItem("medflix:lance")) {
      window.localStorage.removeItem("cocporn:profile");
      window.sessionStorage.setItem("medflix:lance", "1");
    }
  } catch {
    /* stockage indisponible : le site garde son comportement habituel */
  }

  // Plein écran de la fenêtre, tenu à jour par le logiciel.
  window.__medflixFs = true;
  // Le site sait que cette version confirme le lancement de VLC (télécommande)
  // et choisit langue / sous-titres au lancement.
  window.__medflixCaps = { playResult: true, tracks: true, library: true };

  window.addEventListener("keydown", (event) => {
    const key = (event.key || "").toLowerCase();
    const ctrl = event.ctrlKey || event.metaKey;
    // Échap quitte TOUJOURS le plein écran en premier ; rien d'autre ne le reçoit.
    if (key === "escape" && window.__medflixFs) {
      event.preventDefault();
      event.stopImmediatePropagation();
      if (document.fullscreenElement) document.exitFullscreen().catch(() => {});
      window.__medflixFs = false;
      call("window_action", { action: "leave_fullscreen" });
      return;
    }
    const action =
      key === "f11" ? "toggle_fullscreen"
      : key === "f5" || (ctrl && key === "r") ? "reload"
      : ctrl && key === "o" ? "choose_root"
      : ctrl && key === "m" ? "menage"
      : ctrl && key === "q" ? "quit"
      : null;
    if (!action) return;
    event.preventDefault();
    event.stopImmediatePropagation();
    if (action === "reload") window.location.reload();
    // Ménage : fenêtre du site, ouverte directement.
    else if (action === "menage") window.dispatchEvent(new Event("medflix:menage"));
    else call("window_action", { action });
  }, true);

  // Les liens externes s'ouvrent dans le navigateur habituel.
  window.open = (url) => {
    try {
      call("open_external", { url: new URL(url, window.location.href).href });
    } catch {
      /* lien invalide */
    }
    return null;
  };
  window.addEventListener("click", (event) => {
    const link = event.target.closest?.("a[target=_blank]");
    if (!link || !link.href || /^vlc:/i.test(link.href)) return;
    event.preventDefault();
    event.stopImmediatePropagation();
    call("open_external", { url: link.href });
  }, true);

  // Pont avec le suivi de chargement (mini.js) : le logiciel envoie l'état, la page répond.
  window.__medflixBridge = {
    tick(target, view, name) {
      const mini = window.__medflixMini;
      call("mini_report", { report: mini ? mini.update(target, view, name) : null });
    },
  };
})();

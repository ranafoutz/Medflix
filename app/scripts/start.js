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
  window.__medflixCaps = { playResult: true, tracks: true, library: true, film: true, sound: true };

  const leaveFullscreen = () => {
    if (document.fullscreenElement) document.exitFullscreen().catch(() => {});
    window.__medflixFs = false;
    call("window_action", { action: "leave_fullscreen" });
  };

  window.addEventListener("keydown", (event) => {
    const key = (event.key || "").toLowerCase();
    const ctrl = event.ctrlKey || event.metaKey;
    // Échap quitte TOUJOURS le plein écran en premier ; rien d'autre ne le reçoit.
    if (key === "escape" && window.__medflixFs) {
      event.preventDefault();
      event.stopImmediatePropagation();
      leaveFullscreen();
      return;
    }
    const action =
      key === "f11" || (key === "enter" && event.altKey) ? "toggle_fullscreen"
      : key === "f5" || (ctrl && key === "r") ? "reload"
      : ctrl && key === "o" ? "choose_root"
      : ctrl && key === "m" ? "menage"
      : ctrl && key === "q" ? "quit"
      : null;
    if (!action) return;
    event.preventDefault();
    event.stopImmediatePropagation();
    if (event.repeat) return; // touche gardée enfoncée : une seule bascule
    if (action === "reload") window.location.reload();
    // Ménage : fenêtre du site, ouverte directement.
    else if (action === "menage") window.dispatchEvent(new Event("medflix:menage"));
    else call("window_action", { action });
  }, true);

  // Croix du plein écran : descend du bord haut quand la souris le touche, comme dans la
  // version PWA. En « popover », elle passe devant tout le reste.
  let cross = null;
  let timer = 0;
  const hideCross = () => {
    clearTimeout(timer);
    if (cross) cross.dataset.on = "";
  };
  const showCross = () => {
    if (!window.__medflixFs) return;
    if (!cross) {
      const style = document.createElement("style");
      style.textContent = `
      .mf-leave{position:fixed;inset:14px auto auto 50%;margin:0;padding:0;width:48px;height:48px;z-index:2147483647;
        display:flex;align-items:center;justify-content:center;border:1px solid #e8e0cc;border-radius:50%;background:#050506e6;
        color:#e8e0cc;cursor:pointer;box-shadow:0 4px 18px #000c;transform:translate(-50%,-72px);pointer-events:none;
        transition:transform .18s ease-out,background .15s,color .15s}
      .mf-leave[data-on="1"]{transform:translate(-50%,0);pointer-events:auto}
      .mf-leave:hover{background:#e8e0cc;color:#050506}
      .mf-leave svg{width:16px;height:16px;stroke:currentColor;stroke-width:1.6;fill:none}
      @media (prefers-reduced-motion:reduce){.mf-leave{transition:none}}`;
      cross = document.createElement("button");
      cross.type = "button";
      cross.tabIndex = -1;
      cross.className = "mf-leave";
      cross.title = "Quitter le plein écran (Échap, F11 ou Alt+Entrée)";
      cross.setAttribute("aria-label", "Quitter le plein écran");
      cross.innerHTML = '<svg viewBox="0 0 16 16"><path d="M2 2l12 12M14 2L2 14"/></svg>';
      cross.addEventListener("click", (event) => {
        event.stopPropagation();
        hideCross();
        leaveFullscreen();
      });
      document.documentElement.append(style, cross);
    }
    if (cross.dataset.on !== "1") {
      // Vidéo mise en plein écran par le site : seul ce qui est dedans reçoit les clics.
      const full = document.fullscreenElement;
      const host = full && !/^(iframe|video)$/i.test(full.tagName) ? full : document.documentElement;
      if (cross.parentNode !== host) host.append(cross);
      // Remise au premier plan à chaque apparition.
      if (cross.showPopover) {
        cross.popover = "manual";
        if (cross.matches(":popover-open")) cross.hidePopover();
        cross.showPopover();
      }
      cross.getBoundingClientRect(); // part bien d'en haut
      cross.dataset.on = "1";
    }
    clearTimeout(timer);
    timer = setTimeout(hideCross, 2500);
  };
  window.addEventListener("mousemove", (event) => {
    if (event.clientY <= 4) showCross();
    else if (cross?.dataset.on === "1") {
      if (!window.__medflixFs || event.clientY > 110) return hideCross();
      clearTimeout(timer);
      if (!cross.contains(event.target)) timer = setTimeout(hideCross, 2500);
    }
  }, { capture: true, passive: true });

  // Fin de cette vidéo : la croix ressort de son cadre avant que le site ne le retire.
  document.addEventListener("fullscreenchange", () => {
    if (!cross || document.fullscreenElement) return;
    hideCross();
    if (cross.parentNode !== document.documentElement) document.documentElement.append(cross);
  });

  // Touches et souris au-dessus d'une bande-annonce (voir frames.js).
  window.addEventListener("message", (event) => {
    const what = event.data?.medflix;
    if (!what || event.source === window) return;
    if (what === "fullscreen") call("window_action", { action: "toggle_fullscreen" });
    if (what === "top") {
      const frame = [...document.querySelectorAll("iframe")].find((f) => f.contentWindow === event.source);
      if (frame && frame.getBoundingClientRect().top <= 2) showCross();
    }
  });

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

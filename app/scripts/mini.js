// Suivi du téléchargement : grande vue sur la fiche, mini barre quand on la quitte.
(() => {
  if (window.__medflixMini) return;

  const style = document.createElement("style");
  style.textContent = `
  .mf-mini{position:fixed;right:20px;bottom:20px;width:280px;z-index:2147483000;display:flex;flex-direction:column;
    align-items:center;gap:8px;pointer-events:none;font-family:"Bahnschrift","Segoe UI",sans-serif}
  .mf-mini>*{pointer-events:auto}
  .mf-poster{position:relative;width:96px;height:144px;padding:0;border:1px solid #e8e0cc99;background:#050506;color:#e8e0cc;
    cursor:pointer;box-shadow:0 4px 18px #000c;transition:transform .15s,border-color .15s}
  .mf-poster:hover,.mf-poster:focus-visible{transform:translateY(-3px);border-color:#e8e0cc}
  .mf-poster img{display:block;width:100%;height:100%;object-fit:cover}
  .mf-poster .mf-name{display:block;padding:6px;font-size:11px;overflow:hidden}
  .mf-poster .mf-play{position:absolute;left:50%;top:50%;transform:translate(-50%,-50%);width:34px;height:34px;border-radius:50%;
    background:#000b;border:1px solid #e8e0cc;display:flex;align-items:center;justify-content:center;font-size:13px;text-indent:3px}
  .mf-bar{position:relative;width:280px;height:56px;overflow:hidden;background:#050506;box-shadow:0 4px 18px #000c}
  .mf-bar canvas{display:block;width:280px;height:56px}
  .mf-label{position:absolute;left:52px;right:52px;top:18px;height:20px;display:flex;align-items:center;justify-content:center;
    color:#f4efe2;font-size:9px;letter-spacing:.2em;text-indent:.2em;text-transform:uppercase;white-space:nowrap;
    text-shadow:0 0 2px #000,0 0 5px #000,0 0 10px #000}
  .mf-cancel{position:absolute;right:11px;top:13px;width:30px;height:30px;border-radius:50%;border:1px solid #e8e0cc;
    background:#050506;color:#e8e0cc;cursor:pointer;opacity:0}
  .mf-bar:hover .mf-cancel,.mf-cancel:focus-visible{opacity:1}
  .mf-mini.mf-flash .mf-bar{outline:3px solid #fff4d6}
  .mf-stage{position:fixed;inset:0;z-index:2147483100;background:rgba(0,0,0,.95)}
  .mf-frame{position:absolute;left:50%;top:50%;width:560px;padding:14px;border:1px solid #e8e0cc80;background:#050506;
    transform:translate(-50%,-50%);transform-origin:center;box-shadow:0 0 0 1px #000,0 18px 70px #000}
  .mf-frame::before{content:"";position:absolute;inset:5px;border:1px solid #e8e0cc2e;pointer-events:none}
  .mf-art{display:block;width:560px;height:auto}
  .mf-noart{display:flex;align-items:center;justify-content:center;width:560px;height:840px;padding:30px;box-sizing:border-box;
    color:#f4efe2;font:400 22px "Bahnschrift","Segoe UI",sans-serif;letter-spacing:.2em;text-transform:uppercase;text-align:center}
  .mf-big{position:relative;width:560px;height:150px;border-top:1px solid #e8e0cc40}
  .mf-big canvas{display:block;width:560px;height:150px}
  .mf-big .mf-label{left:96px;right:96px;top:59px;height:32px;font-size:12px;letter-spacing:.46em;text-indent:.46em}
  .mf-orn{position:absolute;width:11px;height:11px;border:1px solid #e8e0cc;border-radius:50%;background:#050506;pointer-events:none}
  .mf-orn::after{content:"";position:absolute;left:3.5px;top:3.5px;width:4px;height:4px;border-radius:50%;background:#e8e0cc}
  .mf-quit{position:absolute;right:22px;top:22px;z-index:1;width:34px;height:34px;border-radius:50%;border:1px solid #e8e0cc;
    background:#050506d9;color:#e8e0cc;cursor:pointer;font-size:14px}
  .mf-trailer{position:fixed;inset:0;z-index:2147483600;background:#000}
  .mf-trailer iframe{position:absolute;inset:0;width:100%;height:100%;border:0}
  .mf-trailer button{position:absolute;top:12px;right:12px;width:40px;height:40px;border-radius:50%;border:1px solid #fff;
    background:#000;color:#fff;cursor:pointer;font-size:16px}
  `;
  document.documentElement.appendChild(style);

  let box = null;
  let stage = null; // grande vue
  let setSky = null;
  let reduced = false; // grande vue fermée à la demande
  let trailer = null;
  let cancel = false;
  let current = null;

  const make = (tag, className, content) => {
    const el = document.createElement(tag);
    el.className = className;
    if (tag === "button") el.type = "button";
    if (content) el.textContent = content;
    return el;
  };

  // La fiche ouverte : titre, affiche et vidéo de la vignette de bande-annonce.
  function readCard() {
    const grid = document.querySelector("[data-cp-grid]");
    if (!grid) return null;
    const thumb = grid.querySelector('img[src^="https://i.ytimg.com/vi/"]');
    return {
      grid,
      title: grid.querySelector("h2")?.textContent.trim() || "",
      poster: grid.querySelector("[data-cp-poster] img")?.src || null,
      video: thumb?.src.match(/\/vi\/([\w-]{6,20})\//)?.[1] || null,
    };
  }

  /** La fiche à l'écran est-elle celle du film en cours de chargement ? */
  function follow(target) {
    const card = readCard();
    if (!card) return { open: false, target };
    const sameTitle = target && card.title === target.title;
    const samePoster = target && card.poster === target.poster;
    // Même fiche restée ouverte : le titre OU l'affiche peut y être corrigé.
    const same = !target || (sameTitle && samePoster) || (card.grid.__mfTarget && (sameTitle || samePoster));
    if (!same) return { open: false, target };
    card.grid.__mfTarget = true;
    const video = card.video || (sameTitle ? target.video : null) || null;
    return { open: true, target: { title: card.title, poster: card.poster, video } };
  }

  function closeTrailer() {
    trailer?.remove();
    trailer = null;
  }

  function openTrailer() {
    if (!current?.video) {
      // Bande-annonce pas encore trouvée par la fiche : recherche YouTube dans le navigateur.
      window.open("https://www.youtube.com/results?search_query=" +
        encodeURIComponent((current?.title || "") + " bande annonce"));
      return;
    }
    closeTrailer();
    trailer = make("div", "mf-trailer");
    const frame = document.createElement("iframe");
    frame.src = `https://www.youtube-nocookie.com/embed/${current.video}?autoplay=1&rel=0`;
    frame.allow = "autoplay; encrypted-media; picture-in-picture; fullscreen";
    frame.allowFullscreen = true;
    const close = make("button", "", "✕");
    close.setAttribute("aria-label", "Fermer la bande-annonce");
    close.addEventListener("click", closeTrailer);
    trailer.append(frame, close);
    document.documentElement.appendChild(trailer);
    close.focus();
  }

  window.addEventListener("keydown", (event) => {
    if (event.key !== "Escape" || !trailer) return;
    event.preventDefault();
    event.stopImmediatePropagation();
    closeTrailer();
  }, true);

  // Barre mystique en miniature : étoiles, deux petits astrolabes, rail gradué, matière et front lumineux.
  const W = 280, H = 56;
  const RAIL = { x: 52, y: 18, w: W - 104, h: 20 };
  const ink = (a) => `rgba(232,224,204,${a})`;
  let seed = 41;
  const random = () => ((seed = (seed * 16807) % 2147483647) - 1) / 2147483646;
  const points = (n) => Array.from({ length: n }, () => ({ x: random(), y: random(), r: random(), p: random() * 6.28 }));
  const stars = points(34);
  const dust = points(46);
  const clouds = points(14);
  const still = matchMedia("(prefers-reduced-motion: reduce)").matches;

  function paint(g, t, percent) {
    const dot = (x, y, r, a) => {
      g.fillStyle = ink(a);
      g.beginPath();
      g.arc(x, y, r, 0, Math.PI * 2);
      g.fill();
    };
    const ring = (x, y, rx, ry, angle, a) => {
      g.strokeStyle = ink(a);
      g.lineWidth = 0.7;
      g.beginPath();
      g.ellipse(x, y, rx, ry, angle, 0, Math.PI * 2);
      g.stroke();
    };
    const line = (x1, y1, x2, y2, a) => {
      g.strokeStyle = ink(a);
      g.lineWidth = 0.7;
      g.beginPath();
      g.moveTo(x1, y1);
      g.lineTo(x2, y2);
      g.stroke();
    };
    const mid = RAIL.y + RAIL.h / 2;
    g.fillStyle = "#050506";
    g.fillRect(0, 0, W, H);
    for (const s of stars) dot(s.x * W, s.y * H, 0.3 + s.r ** 3, 0.2 + 0.45 * Math.abs(Math.sin(t * 0.8 + s.p)));
    ring(W / 2, mid, 132, 22, -0.04, 0.14);
    line(6, mid, W - 6, mid, 0.18);

    for (const [x, way] of [[26, 1], [W - 26, -1]]) {
      ring(x, mid, 12, 12, 0, 0.55);
      ring(x, mid, 18, 5, way * 0.5, 0.4);
      const o = way * t * 0.9, c = Math.cos(way * 0.5), s = Math.sin(way * 0.5);
      const px = Math.cos(o) * 18, py = Math.sin(o) * 5;
      dot(x + px * c - py * s, mid + px * s + py * c, 1.5, 0.95);
      dot(x, mid, 1.8, 0.9);
    }

    g.fillStyle = "rgba(0,0,0,.75)";
    g.fillRect(RAIL.x, RAIL.y, RAIL.w, RAIL.h);
    line(RAIL.x, RAIL.y, RAIL.x + RAIL.w, RAIL.y, 0.5);
    line(RAIL.x, RAIL.y + RAIL.h, RAIL.x + RAIL.w, RAIL.y + RAIL.h, 0.5);
    for (let i = 0; i <= 20; i++) {
      const x = RAIL.x + (RAIL.w * i) / 20, size = i % 5 === 0 ? 4 : 2;
      line(x, RAIL.y - 2 - size, x, RAIL.y - 2, i % 5 === 0 ? 0.6 : 0.25);
      line(x, RAIL.y + RAIL.h + 2, x, RAIL.y + RAIL.h + 2 + size, i % 5 === 0 ? 0.6 : 0.25);
    }

    // Avancement mesuré, ou nuage qui va et vient tant qu'il est inconnu.
    const middle = 0.5 + 0.34 * Math.sin(t * 0.9);
    const from = percent === null ? middle - 0.16 : 0;
    const to = percent === null ? middle + 0.16 : percent / 100;
    const x0 = RAIL.x + RAIL.w * from, x1 = RAIL.x + RAIL.w * to;
    g.save();
    g.beginPath();
    g.rect(x0, RAIL.y + 1, x1 - x0, RAIL.h - 2);
    g.clip();
    g.fillStyle = "rgba(98,84,66,.85)";
    g.fillRect(x0, RAIL.y, x1 - x0, RAIL.h);
    g.globalCompositeOperation = "lighter";
    for (const m of clouds) {
      const x = RAIL.x + ((m.x + t * (0.01 + m.r * 0.03)) % 1) * RAIL.w;
      const y = RAIL.y + m.y * RAIL.h, radius = 8 + m.r * 18;
      const halo = g.createRadialGradient(x, y, 0, x, y, radius);
      halo.addColorStop(0, "rgba(222,204,168,.48)");
      halo.addColorStop(1, "rgba(222,204,168,0)");
      g.fillStyle = halo;
      g.fillRect(x - radius, y - radius, radius * 2, radius * 2);
    }
    for (const d of dust) {
      const x = RAIL.x + ((d.x + t * (0.02 + d.r * 0.05)) % 1) * RAIL.w;
      dot(x, RAIL.y + d.y * RAIL.h + Math.sin(t + d.p), 0.2 + d.r ** 3 * 0.8, 0.25 + 0.6 * Math.abs(Math.sin(d.p + t * 0.7)));
    }
    g.restore();
    if (percent !== null) {
      g.globalCompositeOperation = "lighter";
      const glow = g.createRadialGradient(x1, mid, 0, x1, mid, 18);
      glow.addColorStop(0, "rgba(255,244,214,.55)");
      glow.addColorStop(1, "rgba(255,244,214,0)");
      g.fillStyle = glow;
      g.fillRect(x1 - 18, mid - 18, 36, 36);
      line(x1, RAIL.y - 6, x1, RAIL.y + RAIL.h + 6, 0.95);
      for (let i = 0; i < 9; i++) {
        const d = dust[i], life = (t * (0.5 + d.r) + d.x) % 1;
        dot(x1 + life * 16, mid + (d.y - 0.5) * 18, 0.9 * (1 - life), 0.8 * (1 - life));
      }
      g.globalCompositeOperation = "source-over";
      dot(x1, RAIL.y - 9, 1.6, 0.95);
    }
    g.globalCompositeOperation = "source-over";
  }

  let progress = null; // proportion mesurée, null si inconnue
  function animate(canvas) {
    const ratio = window.devicePixelRatio || 1;
    canvas.width = W * ratio;
    canvas.height = H * ratio;
    const g = canvas.getContext("2d");
    g.scale(ratio, ratio);
    let shown = progress ?? 0;
    const step = (ms) => {
      if (!canvas.isConnected) return;
      shown = progress === null ? 0 : shown + (progress - shown) * 0.08;
      paint(g, still ? 0 : ms / 1000, progress === null ? null : shown);
      requestAnimationFrame(step);
    };
    requestAnimationFrame(step);
  }

  function removeBox() {
    box?.remove();
    box = null;
  }

  /** Croix : tout disparaît aussitôt, le logiciel arrête le téléchargement dans la foulée. */
  function stopLoading() {
    cancel = true;
    closeTrailer();
    removeBox();
    removeStage();
  }

  /** La grande vue garde l'affiche à la largeur de la barre ; l'ensemble rétrécit si l'écran est trop bas. */
  function fitStage() {
    const frame = stage?.firstElementChild;
    if (!frame || !frame.offsetHeight) return;
    const scale = Math.min(1, (innerHeight - 32) / frame.offsetHeight, (innerWidth - 32) / frame.offsetWidth);
    frame.style.transform = `translate(-50%,-50%) scale(${scale})`;
  }
  window.addEventListener("resize", fitStage);

  /** Réduit la grande vue : la fiche se ferme et la mini barre prend le relais. */
  function leave() {
    reduced = true;
    removeStage();
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
  }

  function removeStage() {
    stage?.remove();
    stage = null;
    setSky = null;
  }

  function drawStage(view) {
    if (stage && stage.__mfPoster !== current.poster) removeStage();
    if (!stage) {
      stage = make("div", "mf-stage");
      stage.__mfPoster = current.poster;
      stage.addEventListener("click", (event) => {
        event.stopPropagation();
        if (event.target === stage) leave();
      });
      const frame = make("div", "mf-frame");
      if (current.poster) {
        const img = document.createElement("img");
        img.className = "mf-art";
        img.alt = current.title;
        img.addEventListener("load", fitStage);
        img.src = current.poster;
        frame.appendChild(img);
      } else frame.appendChild(make("div", "mf-noart", current.title));
      const big = make("div", "mf-big");
      const canvas = document.createElement("canvas");
      big.append(canvas, make("div", "mf-label"));
      const quit = make("button", "mf-quit", "✕");
      quit.title = "Annuler le chargement";
      quit.setAttribute("aria-label", quit.title);
      quit.addEventListener("click", stopLoading);
      frame.append(big, quit);
      for (const [x, y] of [["left", "top"], ["right", "top"], ["left", "bottom"], ["right", "bottom"]]) {
        const ornament = make("span", "mf-orn");
        ornament.style[x] = ornament.style[y] = "-6px";
        frame.appendChild(ornament);
      }
      stage.appendChild(frame);
      document.documentElement.appendChild(stage);
      setSky = window.__medflixSky(canvas);
      fitStage();
    }
    setSky(view.percent);
    stage.querySelector(".mf-label").textContent = view.label;
  }

  window.addEventListener("keydown", (event) => {
    if (event.key !== "Escape" || !event.isTrusted || !stage || trailer) return;
    event.preventDefault();
    event.stopImmediatePropagation();
    leave();
  }, true);

  function draw(view) {
    if (!box) {
      box = make("div", "mf-mini");
      const poster = make("button", "mf-poster");
      poster.title = "Voir la bande-annonce";
      poster.setAttribute("aria-label", "Voir la bande-annonce");
      if (current.poster) {
        const img = document.createElement("img");
        img.src = current.poster;
        img.alt = "";
        poster.appendChild(img);
      } else poster.appendChild(make("span", "mf-name", current.title));
      poster.appendChild(make("span", "mf-play", "▶"));
      poster.addEventListener("click", openTrailer);
      const bar = make("div", "mf-bar");
      const stop = make("button", "mf-cancel", "✕");
      stop.title = "Annuler le chargement";
      stop.setAttribute("aria-label", stop.title);
      stop.addEventListener("click", stopLoading);
      const sky = document.createElement("canvas");
      bar.append(sky, make("div", "mf-label"), stop);
      box.append(poster, bar);
      progress = view.percent;
      document.documentElement.appendChild(box);
      animate(sky);
    }
    progress = view.percent;
    const bar = box.querySelector(".mf-bar");
    bar.title = current.title;
    bar.querySelector(".mf-label").textContent = view.label;
  }

  window.__medflixMini = {
    /** Appelé par le logiciel pendant le chargement. */
    update(target, view, name) {
      const state = follow(target);
      // Fiche non reconnue : la grande vue s'affiche quand même, avec le nom du fichier.
      current = state.target || { title: name, poster: null, video: null };
      if (cancel) return { target: state.target, cancel };
      if (!state.open) reduced = false;
      const large = !reduced && (state.open || !state.target);
      if (large) {
        removeBox();
        drawStage(view);
      } else {
        removeStage();
        draw(view);
      }
      return { target: state.target, cancel };
    },
    flash() {
      if (!box) return;
      box.classList.add("mf-flash");
      setTimeout(() => box?.classList.remove("mf-flash"), 700);
    },
    end() {
      removeBox();
      removeStage();
      reduced = false;
      closeTrailer();
      cancel = false;
      current = null;
      for (const grid of document.querySelectorAll("[data-cp-grid]")) delete grid.__mfTarget;
    },
  };
})();

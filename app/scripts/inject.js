// Fiche film allégée, appliquée seulement dans le logiciel PC.
(() => {
  if (window.__medflix) return;
  window.__medflix = true;

  const style = document.createElement("style");
  style.textContent = `
  /* Les petites fenêtres (.fixed : choix d'épisode, chemin du dossier) restent utilisables. */
  [data-cp-hide],[data-cp-vlc]>:not(.fixed){display:none!important}
  [data-cp-vlc]{margin:0!important}
  [data-cp-poster]{cursor:pointer}
  [data-cp-grid]{position:relative}
  [data-cp-grid] h2{padding-right:52px}
  [data-cp-column]{padding-bottom:16px!important}
  [data-cp-column]>div:first-child{gap:8px!important}
  [data-cp-trailer]{margin-top:14px!important}
  [data-cp-yearrow]{display:flex;flex-wrap:wrap;align-items:center;column-gap:8px}
  [data-cp-yearrow]>:first-child{width:100%}
  .cp-pen{border:0;background:transparent;color:#e8e0cc;cursor:pointer;opacity:0;padding:0 4px;font-size:15px;line-height:1;transition:opacity .15s}
  [data-cp-yearrow]:hover .cp-pen,[data-cp-origin]:hover .cp-pen,.cp-pen:focus-visible{opacity:1}
  [data-cp-yearrow][data-cp-editing]>:nth-child(2),[data-cp-yearrow][data-cp-editing] .cp-pen{display:none}
  .cp-year{width:6.5em;background:transparent;border:0;border-bottom:1px solid #e8e0cc;color:inherit;outline:0}
  /* Origine : seul le choix actuel est visible */
  [data-cp-origin]{border-color:transparent!important;overflow:visible!important}
  [data-cp-origin]>span:not(.cp-pen){padding-left:0!important}
  [data-cp-origin]:not([data-cp-open])>button:not(.bg-primary):not(.cp-pen){display:none!important}
  [data-cp-origin]:not([data-cp-open])>button.bg-primary{border-radius:999px}
  [data-cp-origin][data-cp-open] .cp-pen{opacity:1}
  .cp-seen{position:absolute;top:16px;right:16px;z-index:5;width:36px;height:36px;border-radius:50%;
    border:1px solid #ffffff66;background:#000;color:#ffffff66;cursor:pointer;display:flex;align-items:center;justify-content:center}
  .cp-seen:hover{border-color:#fff;color:#fff}
  .cp-seen[aria-pressed=true]{background:#e8e0cc;border-color:#e8e0cc;color:#000}
  .cp-seen:disabled{opacity:.5}
  `;
  document.documentElement.appendChild(style);

  const text = (el) => (el ? el.textContent.trim().replace(/’/g, "'") : "");
  const mark = (el, name) => el.hasAttribute(name) || el.setAttribute(name, "");

  function pen(label) {
    const button = document.createElement("button");
    button.type = "button";
    button.className = "cp-pen";
    button.textContent = "✎";
    button.title = label;
    button.setAttribute("aria-label", label);
    return button;
  }

  // L'année affichée en haut devient modifiable ; l'enregistrement passe par le champ d'origine du site.
  function setupYear(column) {
    const spans = [...column.querySelectorAll("span")];
    const hidden = spans.find((s) => text(s) === "Année" && s.nextElementSibling?.tagName === "INPUT");
    if (!hidden) return;
    const control = hidden.parentElement;
    const row = [...column.querySelectorAll("div")].find(
      (d) => text(d.firstElementChild) === "Année" && d.firstElementChild.tagName === "DIV",
    );
    // Sans année en haut, on garde le champ du site pour pouvoir la saisir.
    if (!row) return control.removeAttribute("data-cp-hide");
    mark(control, "data-cp-hide");
    mark(row, "data-cp-yearrow");
    if (row.querySelector(".cp-pen,.cp-year")) return;
    const button = pen("Modifier l'année");
    button.addEventListener("click", (event) => {
      event.stopPropagation();
      const before = text(row.children[1]);
      const input = document.createElement("input");
      input.type = "number";
      input.className = "cp-year";
      input.value = before;
      let finished = false;
      const finish = (save) => {
        if (finished) return;
        finished = true;
        const value = input.value.trim();
        row.removeAttribute("data-cp-editing");
        input.remove();
        if (!save || value === before || !/^(18|19|20|21)\d\d$/.test(value)) return;
        const original = control.querySelector("input");
        original.value = value;
        original.dispatchEvent(new FocusEvent("focusout", { bubbles: true }));
      };
      input.addEventListener("keydown", (e) => {
        if (e.key !== "Enter" && e.key !== "Escape") return;
        e.preventDefault();
        e.stopPropagation(); // Échap annule la saisie sans fermer la fiche
        finish(e.key === "Enter");
      });
      input.addEventListener("blur", () => finish(true));
      // Les événements de notre champ ne doivent pas atteindre le site.
      input.addEventListener("focusout", (e) => e.stopPropagation());
      row.setAttribute("data-cp-editing", "");
      row.appendChild(input);
      input.focus();
      input.select();
    });
    row.appendChild(button);
  }

  function setupOrigin(column) {
    const label = [...column.querySelectorAll("span")].find(
      (s) => text(s) === "Origine" && s.nextElementSibling?.tagName === "BUTTON",
    );
    if (!label) return;
    const box = label.parentElement;
    mark(box, "data-cp-origin");
    if (box.querySelector(".cp-pen")) return;
    const button = pen("Modifier l'origine");
    button.addEventListener("click", (event) => {
      event.stopPropagation();
      box.toggleAttribute("data-cp-open");
    });
    box.addEventListener("click", (event) => {
      const choice = event.target.closest("button");
      // On referme après que le site a traité le choix.
      if (choice && choice !== button) setTimeout(() => box.removeAttribute("data-cp-open"), 0);
    });
    box.addEventListener("mouseleave", () => box.removeAttribute("data-cp-open"));
    box.appendChild(button);
  }

  // Petit signe « vu » en haut à droite : il actionne le bouton d'origine, masqué.
  function setupSeen(grid, column) {
    const original = [...column.querySelectorAll("button")].find((b) => ["Vu", "À voir"].includes(text(b)));
    if (!original) return;
    mark(original, "data-cp-hide");
    let seen = grid.querySelector(":scope > .cp-seen");
    if (!seen) {
      seen = document.createElement("button");
      seen.type = "button";
      seen.className = "cp-seen";
      seen.innerHTML =
        '<svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="3" aria-hidden="true"><path d="M4 12l5 5L20 6"/></svg>';
      seen.addEventListener("click", (event) => {
        event.stopPropagation();
        grid.querySelector("[data-cp-seen-source]")?.click();
      });
      grid.appendChild(seen);
    }
    mark(original, "data-cp-seen-source");
    const watched = text(original) === "Vu";
    const title = watched ? "Vu (cliquer pour repasser en « À voir »)" : "Marquer comme vu";
    if (seen.getAttribute("aria-pressed") !== String(watched)) seen.setAttribute("aria-pressed", String(watched));
    if (seen.title !== title) {
      seen.title = title;
      seen.setAttribute("aria-label", title);
    }
    if (seen.disabled !== original.disabled) seen.disabled = original.disabled;
  }

  // La miniature de bande-annonce prend la place restante, pour que tout tienne sans défiler.
  function fit() {
    for (const trailer of document.querySelectorAll("[data-cp-trailer]")) {
      const column = trailer.closest("[data-cp-column]");
      const frame = trailer.firstElementChild?.nextElementSibling;
      if (!column || !frame) continue;
      const wide = window.innerWidth >= 1600;
      const biggest = wide ? 420 : 360;
      trailer.style.maxWidth = biggest + "px";
      const top = column.getBoundingClientRect().top - column.scrollTop;
      let bottom = top;
      for (const child of column.children) {
        const box = child.getBoundingClientRect();
        if (box.height && getComputedStyle(child).position !== "fixed") bottom = Math.max(bottom, box.bottom);
      }
      const overflow = bottom - top + 16 - column.clientHeight;
      if (overflow > 0) {
        const height = frame.getBoundingClientRect().height - overflow;
        trailer.style.maxWidth = Math.max(240, Math.floor((height * 16) / 9)) + "px";
      }
    }
  }

  function apply() {
    for (const el of document.querySelectorAll("a,button")) {
      const label = text(el);
      if (label === "Ouvrir dans OneDrive" || label === "Copier le chemin d'accès" ||
          (label === "Bande-annonce" && el.classList.contains("mt-4"))) {
        mark(el, "data-cp-hide");
      }
      if (label !== "Ouvrir dans VLC") continue;
      const box = el.parentElement;
      mark(box, "data-cp-vlc");
      mark(el, "data-cp-play");
      // La fiche est une grille : l'affiche en est le premier élément.
      const grid = box.closest(".grid");
      const poster = grid?.firstElementChild;
      if (!poster || poster.contains(box)) continue;
      const column = poster.nextElementSibling;
      mark(grid, "data-cp-grid");
      mark(poster, "data-cp-poster");
      mark(column, "data-cp-column");
      for (const div of column.querySelectorAll("div")) {
        if (div.children.length === 0 && text(div) === "Aperçu") {
          mark(div, "data-cp-hide");
          mark(div.parentElement, "data-cp-trailer");
        }
      }
      setupYear(column);
      setupOrigin(column);
      setupSeen(grid, column);
    }
    fit();
  }

  // Clic n'importe où sur l'affiche = lancer le film.
  window.addEventListener("click", (event) => {
    const poster = event.target.closest?.("[data-cp-poster]");
    if (!poster) return;
    const overlay = event.target.closest(".fixed");
    if (overlay && poster.contains(overlay)) return;
    const play = poster.closest(".grid")?.querySelector("[data-cp-play]");
    if (!play) return;
    event.preventDefault();
    event.stopImmediatePropagation();
    play.click();
  }, true);

  let queued = false;
  const later = () => {
    if (queued) return;
    queued = true;
    requestAnimationFrame(() => {
      queued = false;
      apply();
    });
  };
  new MutationObserver(later).observe(document.documentElement, {
    childList: true, subtree: true, characterData: true,
    attributes: true, attributeFilter: ["class", "disabled"],
  });
  window.addEventListener("resize", later);
  apply();
})();

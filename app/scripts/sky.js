// Barre « interstellaire » : géométrie fine (orbites, graduations) et matière (nébuleuse, poussière, grain).
// Dessine la grande barre sur le canvas donné ; renvoie la fonction qui reçoit le pourcentage.
window.__medflixSky = (canvas) => {
const W = 560, H = 150;
const BAR = { x: 96, y: 59, w: W - 192, h: 32 };
const ratio = window.devicePixelRatio || 1;
canvas.width = W * ratio;
canvas.height = H * ratio;
const g = canvas.getContext("2d");
g.scale(ratio, ratio);
const still = matchMedia("(prefers-reduced-motion: reduce)").matches;

let seed = 41;
const random = () => ((seed = (seed * 16807) % 2147483647) - 1) / 2147483646;

// Bruit fractal raccordable horizontalement : c'est la « matière ».
function noiseTexture(width, height, contrast) {
  const layers = [8, 16, 32, 64, 128].map((cells) => {
    const rows = Math.max(2, Math.round((cells * height) / width) + 2);
    return { cells, rows, v: Array.from({ length: cells * (rows + 1) }, random) };
  });
  const smooth = (t) => t * t * (3 - 2 * t);
  const sample = (l, x, y) => {
    const fx = (x / width) * l.cells, fy = (y / width) * l.cells;
    const ix = Math.floor(fx), iy = Math.floor(fy), tx = smooth(fx - ix), ty = smooth(fy - iy);
    const at = (a, b) => l.v[(((a % l.cells) + l.cells) % l.cells) + (b % l.rows) * l.cells];
    const top = at(ix, iy) + (at(ix + 1, iy) - at(ix, iy)) * tx;
    const low = at(ix, iy + 1) + (at(ix + 1, iy + 1) - at(ix, iy + 1)) * tx;
    return top + (low - top) * ty;
  };
  const out = document.createElement("canvas");
  out.width = width;
  out.height = height;
  const c = out.getContext("2d");
  const image = c.createImageData(width, height);
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      // Déformation du domaine : donne des filaments plutôt que des taches.
      const wx = x + (sample(layers[1], x, y + 40) - 0.5) * 60;
      const wy = Math.max(0, y + (sample(layers[1], x + 97, y) - 0.5) * 30);
      let n = 0, amp = 0.5;
      for (const l of layers) {
        n += sample(l, wx, wy) * amp;
        amp *= 0.56;
      }
      const v = Math.pow(Math.min(1, Math.max(0, (n - 0.34) * 1.9)), contrast);
      const i = (y * width + x) * 4;
      image.data[i] = 70 + 185 * v;
      image.data[i + 1] = 62 + 180 * v;
      image.data[i + 2] = 60 + 160 * v;
      image.data[i + 3] = 255 * Math.min(1, v * 1.25);
    }
  }
  c.putImageData(image, 0, 0);
  return out;
}
const matter = noiseTexture(512, 64, 2.1);
const veil = noiseTexture(512, 150, 2.4);

const stars = Array.from({ length: 110 }, () => ({
  x: random() * W, y: random() * H, r: random() ** 3 * 1.2 + 0.25, a: 0.15 + random() * 0.6, p: random() * 6.28,
}));
const dust = Array.from({ length: 340 }, () => ({
  x: random(), y: random(), r: random() ** 3 * 0.9 + 0.2, v: 0.008 + random() * 0.035, p: random() * 6.28,
}));
const grain = document.createElement("canvas");
grain.width = W;
grain.height = H;
{
  const c = grain.getContext("2d");
  for (let i = 0; i < 9000; i++) {
    c.fillStyle = random() > 0.5 ? "rgba(255,248,230,.09)" : "rgba(0,0,0,.35)";
    c.fillRect(random() * W, random() * H, 1, 1);
  }
}

const ink = (a) => `rgba(232,224,204,${a})`;
function line(x1, y1, x2, y2, a, width = 0.7) {
  g.strokeStyle = ink(a);
  g.lineWidth = width;
  g.beginPath();
  g.moveTo(x1, y1);
  g.lineTo(x2, y2);
  g.stroke();
}
function ring(x, y, rx, ry, angle, a, width = 0.7) {
  g.strokeStyle = ink(a);
  g.lineWidth = width;
  g.beginPath();
  g.ellipse(x, y, rx, ry, angle, 0, Math.PI * 2);
  g.stroke();
}
function dot(x, y, r, a) {
  g.fillStyle = ink(a);
  g.beginPath();
  g.arc(x, y, r, 0, Math.PI * 2);
  g.fill();
}
/** Instrument céleste : orbites inclinées, triangle inscrit et corps en rotation. */
function orrery(x, y, t, way) {
  ring(x, y, 27, 27, 0, 0.5);
  ring(x, y, 18, 18, 0, 0.22);
  ring(x, y, 38, 11, way * 0.5, 0.38);
  ring(x, y, 38, 11, -way * 0.5, 0.2);
  const turn = way * t * 0.22;
  g.strokeStyle = ink(0.45);
  g.beginPath();
  for (let i = 0; i <= 3; i++) {
    const a = turn + (i * Math.PI * 2) / 3;
    g[i ? "lineTo" : "moveTo"](x + Math.cos(a) * 18, y + Math.sin(a) * 18);
  }
  g.stroke();
  const o = way * t * 0.9, c = Math.cos(way * 0.5), s = Math.sin(way * 0.5);
  const px = Math.cos(o) * 38, py = Math.sin(o) * 11;
  dot(x + px * c - py * s, y + px * s + py * c, 1.9, 0.95);
  dot(x, y, 2.4, 0.9);
  for (let i = 0; i < 36; i++) {
    const a = (i / 36) * Math.PI * 2 - turn * 0.4, far = i % 9 === 0 ? 34 : 31;
    line(x + Math.cos(a) * 29, y + Math.sin(a) * 29, x + Math.cos(a) * far, y + Math.sin(a) * far, 0.28);
  }
}

let target = null; // proportion réellement mesurée, null si inconnue
let shown = 0;

function frame(ms) {
  const t = still ? 0 : ms / 1000;
  g.globalCompositeOperation = "source-over";
  g.fillStyle = "#050506";
  g.fillRect(0, 0, W, H);

  g.globalAlpha = 0.26;
  const drift = (t * 4) % 512;
  for (let x = -drift; x < W; x += 512) g.drawImage(veil, x, 0);
  g.globalAlpha = 1;
  for (const s of stars) dot(s.x, s.y, s.r, s.a * (0.75 + 0.25 * Math.sin(t * 1.3 + s.p)));

  // Grandes trajectoires qui traversent le cadre
  ring(W / 2, H / 2, 252, 52, -0.045, 0.13);
  ring(W / 2, H / 2, 205, 66, 0.07, 0.09);
  ring(W / 2, H / 2, 70, 70, 0, 0.07);
  line(10, H / 2, W - 10, H / 2, 0.16);
  line(W / 2, 12, W / 2, BAR.y - 6, 0.28);
  line(W / 2, BAR.y + BAR.h + 6, W / 2, H - 12, 0.28);
  for (const [y, r] of [[22, 3.5], [H - 22, 2]]) ring(W / 2, y, r, r, 0, 0.7);

  // Rail et graduations
  g.fillStyle = "rgba(0,0,0,.72)";
  g.fillRect(BAR.x, BAR.y, BAR.w, BAR.h);
  line(BAR.x, BAR.y - 0.5, BAR.x + BAR.w, BAR.y - 0.5, 0.5);
  line(BAR.x, BAR.y + BAR.h + 0.5, BAR.x + BAR.w, BAR.y + BAR.h + 0.5, 0.5);
  for (let i = 0; i <= 40; i++) {
    const x = BAR.x + (BAR.w * i) / 40, size = i % 10 === 0 ? 7 : 3;
    line(x, BAR.y - 3 - size, x, BAR.y - 3, i % 10 === 0 ? 0.65 : 0.25);
    line(x, BAR.y + BAR.h + 3, x, BAR.y + BAR.h + 3 + size, i % 10 === 0 ? 0.65 : 0.25);
  }

  // La matière : remplit le rail selon la mesure, ou dérive tant qu'elle est inconnue.
  let from = 0, to;
  if (target === null) {
    const middle = 0.5 + 0.38 * Math.sin(t * 0.9);
    from = middle - 0.17;
    to = middle + 0.17;
  } else {
    shown += (target - shown) * (still ? 1 : 0.08);
    to = shown;
  }
  const x0 = BAR.x + BAR.w * Math.max(0, from), x1 = BAR.x + BAR.w * Math.min(1, to);
  if (x1 > x0) {
    g.save();
    g.beginPath();
    g.rect(x0, BAR.y + 1, x1 - x0, BAR.h - 2);
    g.clip();
    const body = g.createLinearGradient(x0, 0, x1, 0);
    body.addColorStop(0, target === null ? "rgba(232,224,204,0)" : "rgba(34,29,26,.92)");
    body.addColorStop(target === null ? 0.5 : 1, "rgba(104,90,70,.88)");
    if (target === null) body.addColorStop(1, "rgba(232,224,204,0)");
    g.fillStyle = body;
    g.fillRect(x0, BAR.y, x1 - x0, BAR.h);
    g.globalCompositeOperation = "lighter";
    for (const [speed, alpha, lift] of [[14, 0.62, 0], [-7, 0.28, -24]]) {
      const shift = ((t * speed) % 512 + 512) % 512;
      g.globalAlpha = target === null ? alpha * 0.6 : alpha;
      for (let x = BAR.x - shift; x < BAR.x + BAR.w; x += 512) g.drawImage(matter, x, BAR.y + lift);
    }
    g.globalAlpha = 1;
    g.globalCompositeOperation = "source-over";
    // Cœur assombri : le temps restant reste lisible sur la matière.
    const calm = g.createRadialGradient(0, 0, 0, 0, 0, 1);
    calm.addColorStop(0, "rgba(0,0,0,.68)");
    calm.addColorStop(0.65, "rgba(0,0,0,.45)");
    calm.addColorStop(1, "rgba(0,0,0,0)");
    g.save();
    g.translate(W / 2, H / 2);
    g.scale(140, 20);
    g.fillStyle = calm;
    g.fillRect(-1, -1, 2, 2);
    g.restore();
    if (target === null) {
      // Les deux extrémités du nuage s'évaporent.
      const fade = g.createLinearGradient(BAR.x + BAR.w * from, 0, BAR.x + BAR.w * to, 0);
      fade.addColorStop(0, "rgba(0,0,0,1)");
      fade.addColorStop(0.35, "rgba(0,0,0,0)");
      fade.addColorStop(0.65, "rgba(0,0,0,0)");
      fade.addColorStop(1, "rgba(0,0,0,1)");
      g.fillStyle = fade;
      g.fillRect(x0, BAR.y, x1 - x0, BAR.h);
    }
    for (const d of dust) {
      const x = BAR.x + ((d.x + t * d.v) % 1) * BAR.w;
      dot(x, BAR.y + d.y * BAR.h + Math.sin(t + d.p) * 1.5, d.r, 0.25 + 0.6 * Math.abs(Math.sin(d.p + t * 0.7)));
    }
    g.restore();
  }
  if (target !== null && x1 > BAR.x) {
    // Front lumineux et poussière qui s'en échappe
    g.globalCompositeOperation = "lighter";
    const halo = g.createRadialGradient(x1, H / 2, 0, x1, H / 2, 30);
    halo.addColorStop(0, "rgba(255,244,214,.5)");
    halo.addColorStop(1, "rgba(255,244,214,0)");
    g.fillStyle = halo;
    g.fillRect(x1 - 30, H / 2 - 30, 60, 60);
    line(x1, BAR.y - 11, x1, BAR.y + BAR.h + 11, 0.95, 1);
    for (let i = 0; i < 26; i++) {
      const d = dust[i], life = (t * (0.35 + d.v * 9) + d.x) % 1;
      dot(x1 + life * 34, H / 2 + (d.y - 0.5) * 34 * (0.5 + life), d.r * (1 - life), 0.8 * (1 - life));
    }
    g.globalCompositeOperation = "source-over";
    ring(x1, BAR.y - 15, 3.5, 3.5, 0, 0.9);
    dot(x1, BAR.y + BAR.h + 15, 1.8, 0.9);
  }

  orrery(48, H / 2, t, 1);
  orrery(W - 48, H / 2, t, -1);
  g.drawImage(grain, 0, 0);
  if (!still && canvas.isConnected) requestAnimationFrame(frame);
}
requestAnimationFrame(frame);

return (percent) => {
  target = percent === null ? null : percent / 100;
  if (still) requestAnimationFrame(frame);
};
};

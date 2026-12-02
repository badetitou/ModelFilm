//! Gource-like view: domains are nodes, call edges between cells are lifted to
//! arcs between domains. Node radius follows the chosen metric, edge width the
//! number of calls, and arcs carry moving particles during a changed interval.

import { css, domainColor, heat, cellHeat } from './scale.js';
import { frameAt } from './matrix.js';

function metricOf(cell, metric) {
  if (metric === 'loc') return cell[2];
  if (metric === 'complexity') return cell[3];
  return cell[1];
}

function domainIndex(film) {
  return new Map(film.domains.map((domain, i) => [domain, i]));
}

function aggregates(frame, film, metric, hiddenLayers, index = domainIndex(film)) {
  const nodes = new Map();
  const links = new Map();
  for (const cell of frame.cells) {
    const meta = film.cells[cell[0]];
    if (!meta || hiddenLayers.has(meta.layer)) continue;
    const di = index.get(meta.domain);
    if (di === undefined) continue;
    nodes.set(di, (nodes.get(di) || 0) + metricOf(cell, metric));
  }
  for (const edge of frame.edges) {
    const a = film.cells[edge[0]];
    const b = film.cells[edge[1]];
    if (!a || !b || hiddenLayers.has(a.layer) || hiddenLayers.has(b.layer)) continue;
    const from = index.get(a.domain);
    const to = index.get(b.domain);
    if (from === undefined || to === undefined || from === to) continue;
    const key = `${from}:${to}`;
    links.set(key, (links.get(key) || 0) + edge[2]);
  }
  const changed = new Map();
  for (const change of frame.changed) {
    const meta = film.cells[change[0]];
    if (!meta || hiddenLayers.has(meta.layer)) continue;
    const di = index.get(meta.domain);
    if (di === undefined) continue;
    const entry = changed.get(di) || { files: 0, added: 0, deleted: 0 };
    entry.files += change[1];
    entry.added += change[2];
    entry.deleted += change[3];
    changed.set(di, entry);
  }
  return { nodes, links, changed };
}

function positions(film, width, height) {
  const cx = width / 2;
  const cy = height / 2 + 6;
  const radius = Math.max(40, Math.min(width, height) * 0.35);
  return film.domains.map((_, i) => {
    const angle = (i / Math.max(1, film.domains.length)) * Math.PI * 2 - Math.PI / 2;
    return { x: cx + Math.cos(angle) * radius, y: cy + Math.sin(angle) * radius, angle };
  });
}

export function draw(state) {
  const { ctx, film, width, height, metric, hiddenLayers } = state;
  const { i, next, frac } = frameAt(film, state.t);
  const index = domainIndex(film);
  const a = aggregates(film.frames[i], film, metric, hiddenLayers, index);
  const b = aggregates(film.frames[next], film, metric, hiddenLayers, index);
  const pos = positions(film, width, height);
  let maxNode = 1;
  let maxLink = 1;
  for (const value of a.nodes.values()) if (value > maxNode) maxNode = value;
  for (const value of b.nodes.values()) if (value > maxNode) maxNode = value;
  for (const value of a.links.values()) if (value > maxLink) maxLink = value;
  for (const value of b.links.values()) if (value > maxLink) maxLink = value;
  const now = state.now / 1000;

  ctx.clearRect(0, 0, width, height);

  // Soft radial backdrop.
  const cx = width / 2;
  const cy = height / 2 + 6;
  const glow = ctx.createRadialGradient(cx, cy, 0, cx, cy, Math.max(width, height) * 0.5);
  glow.addColorStop(0, 'rgba(24,38,64,0.35)');
  glow.addColorStop(1, 'rgba(8,11,18,0)');
  ctx.fillStyle = glow;
  ctx.fillRect(0, 0, width, height);

  const radiusOf = (di) => {
    const from = a.nodes.get(di) || 0;
    const to = b.nodes.get(di) || 0;
    const value = from + (to - from) * frac;
    return 6 + Math.sqrt(Math.max(0, value) / maxNode) * Math.min(46, Math.min(width, height) * 0.07);
  };

  // Arcs.
  for (const key of new Set([...a.links.keys(), ...b.links.keys()])) {
    const [from, to] = key.split(':').map(Number);
    const p = pos[from];
    const q = pos[to];
    if (!p || !q) continue;
    const w = (a.links.get(key) || 0) + ((b.links.get(key) || 0) - (a.links.get(key) || 0)) * frac;
    if (w <= 0) continue;
    const alpha = 0.08 + 0.5 * (w / maxLink);
    const mx = (p.x + q.x) / 2 + (cy - (p.y + q.y) / 2) * 0.35;
    const my = (p.y + q.y) / 2 + (cx - (p.x + q.x) / 2) * 0.35;
    ctx.strokeStyle = `rgba(122,162,247,${alpha})`;
    ctx.lineWidth = Math.max(0.6, Math.min(5, w / Math.max(1, maxLink) * 5));
    ctx.beginPath();
    ctx.moveTo(p.x, p.y);
    ctx.quadraticCurveTo(mx, my, q.x, q.y);
    ctx.stroke();

    // Travelling dots: a quiet animation that reads as activity, not motion
    // sickness. Two or three per arc, paced by the clock, not by frame index.
    const dots = Math.min(3, 1 + Math.floor(w / Math.max(1, maxLink) * 3));
    ctx.fillStyle = `rgba(219,230,255,${alpha + 0.15})`;
    for (let k = 0; k < dots; k++) {
      const u = (now * 0.18 + k / dots + from * 0.13) % 1;
      const inv = 1 - u;
      const x = inv * inv * p.x + 2 * inv * u * mx + u * u * q.x;
      const y = inv * inv * p.y + 2 * inv * u * my + u * u * q.y;
      ctx.beginPath();
      ctx.arc(x, y, 1.8, 0, Math.PI * 2);
      ctx.fill();
    }
  }

  // Domains.
  film.domains.forEach((domain, di) => {
    const p = pos[di];
    const from = a.nodes.get(di) || 0;
    const to = b.nodes.get(di) || 0;
    if (from <= 0 && to <= 0) return;
    const value = from + (to - from) * frac;
    const r = radiusOf(di);
    const color = domainColor(di);
    const rgb = heat(value, maxNode);

    let hot = 0;
    film.cells.forEach((cell, id) => {
      if (cell.domain === domain && !hiddenLayers.has(cell.layer)) {
        hot = Math.max(hot, cellHeat(state, id, i, next, frac));
      }
    });
    if (hot > 0.01) {
      ctx.fillStyle = `rgba(255,122,92,${0.3 * hot})`;
      ctx.beginPath();
      ctx.arc(p.x, p.y, r + 8 + 14 * hot, 0, Math.PI * 2);
      ctx.fill();
    }

    ctx.shadowColor = color;
    ctx.shadowBlur = 14;
    ctx.fillStyle = css(rgb);
    ctx.beginPath();
    ctx.arc(p.x, p.y, r, 0, Math.PI * 2);
    ctx.fill();
    ctx.shadowBlur = 0;
    ctx.strokeStyle = color;
    ctx.lineWidth = 1.5;
    ctx.stroke();

    ctx.fillStyle = '#c8d3e8';
    ctx.font = '11px -apple-system, sans-serif';
    ctx.textAlign = 'center';
    ctx.textBaseline = 'top';
    const label = domain.length > 22 ? `${domain.slice(0, 21)}…` : domain;
    ctx.fillText(label, p.x, p.y + r + 6);
    if (r > 16) {
      ctx.fillStyle = 'rgba(8,11,18,0.75)';
      ctx.font = '600 11px -apple-system, sans-serif';
      ctx.textBaseline = 'middle';
      ctx.fillText(String(Math.round(value)), p.x, p.y);
    }
  });

  ctx.fillStyle = '#7482a0';
  ctx.font = '11px -apple-system, sans-serif';
  ctx.textAlign = 'left';
  ctx.textBaseline = 'alphabetic';
  ctx.fillText(
    `${a.nodes.size} domaines · arcs = appels entre domaines`,
    18,
    height - 14,
  );
}

export function hitTest(state, x, y) {
  const pos = positions(state.film, state.width, state.height);
  const { i } = frameAt(state.film, state.t);
  const index = domainIndex(state.film);
  const nodes = aggregates(state.film.frames[i], state.film, state.metric, state.hiddenLayers, index).nodes;
  const maxNode = Math.max(1, ...nodes.values());
  let best = null;
  let bestDist = Infinity;
  pos.forEach((p, di) => {
    const value = nodes.get(di) || 0;
    if (value <= 0) return;
    const r = 6 + Math.sqrt(value / maxNode) * Math.min(46, Math.min(state.width, state.height) * 0.07) + 8;
    const d = Math.hypot(p.x - x, p.y - y);
    if (d < r && d < bestDist) {
      bestDist = d;
      best = { kind: 'domain', index: di };
    }
  });
  return best;
}

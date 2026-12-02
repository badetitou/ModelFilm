//! The layer x domain matrix: one row per layer, one column per domain, one
//! tile per cell. Columns are ordered by first appearance in history, so a new
//! domain grows the matrix to the right as the film plays.

import { css, heat, cellHeat } from './scale.js';

const PAD = { left: 132, right: 26, top: 76, bottom: 34 };

function metricOf(cell, metric) {
  if (metric === 'loc') return cell[2];
  if (metric === 'complexity') return cell[3];
  return cell[1];
}

export function layout(state) {
  const { film, width, height } = state;
  const layers = film.layers;
  const domains = film.domains;
  const innerW = Math.max(80, width - PAD.left - PAD.right);
  const innerH = Math.max(60, height - PAD.top - PAD.bottom);
  const cw = innerW / Math.max(1, domains.length);
  const rh = innerH / Math.max(1, layers.length);
  const column = new Map(film.domains.map((d, i) => [d, i]));
  const row = new Map(film.layers.map((l, i) => [l.id, i]));
  return { cw, rh, column, row, innerW, innerH };
}

function cellRect(state, l, cell) {
  const { cw, rh, column, row } = layout(state);
  const col = column.get(cell.domain);
  const r = row.get(cell.layer);
  if (col === undefined || r === undefined) return null;
  return {
    x: PAD.left + col * cw + 2,
    y: PAD.top + r * rh + 2,
    w: Math.max(1, cw - 4),
    h: Math.max(1, rh - 4),
  };
}

export function frameAt(film, t) {
  const i = Math.max(0, Math.min(film.frames.length - 1, Math.floor(t)));
  const next = Math.min(film.frames.length - 1, i + 1);
  const frac = Math.max(0, Math.min(1, t - i));
  return { i, next, frac };
}

function lerp(a, b, f) {
  return a + (b - a) * f;
}

function frameCells(frame) {
  const map = new Map();
  for (const c of frame.cells) map.set(c[0], c);
  return map;
}

export function draw(state) {
  const { ctx, film, width, height, metric, hiddenLayers } = state;
  const { cw, rh } = layout(state);
  const { i, next, frac } = frameAt(film, state.t);
  const a = film.frames[i];
  const b = film.frames[next];
  const ca = frameCells(a);
  const cb = frameCells(b);
  const cells = new Set([...ca.keys(), ...cb.keys()]);
  let max = 1;
  for (const id of cells) {
    const value = Math.max(metricOf(ca.get(id) || [0, 0, 0, 0], metric), metricOf(cb.get(id) || [0, 0, 0, 0], metric));
    if (value > max) max = value;
  }
  const changes = new Map(a.changed.map((c) => [c[0], c]));

  ctx.clearRect(0, 0, width, height);

  // Rows and their labels.
  film.layers.forEach((layer, r) => {
    const y = PAD.top + r * rh;
    ctx.fillStyle = r % 2 ? '#0b101b' : '#0d1422';
    ctx.fillRect(PAD.left - 6, y, width - PAD.left - PAD.right + 6, rh - 1);
    const off = hiddenLayers.has(layer.id);
    ctx.globalAlpha = off ? 0.32 : 1;
    ctx.fillStyle = '#94a3c4';
    ctx.font = '600 12px -apple-system, sans-serif';
    ctx.textAlign = 'right';
    ctx.textBaseline = 'middle';
    const label = layer.label.length > 18 ? `${layer.label.slice(0, 17)}…` : layer.label;
    ctx.fillText(label, PAD.left - 12, y + rh / 2);
    ctx.globalAlpha = 1;
  });

  // Column separators and domain labels (rotated).
  ctx.save();
  ctx.font = '11px -apple-system, sans-serif';
  ctx.textAlign = 'left';
  ctx.textBaseline = 'middle';
  film.domains.forEach((domain, col) => {
    const x = PAD.left + col * cw;
    if (col % 5 === 0 || cw > 26) {
      ctx.fillStyle = '#151d2e';
      ctx.fillRect(x, PAD.top - 1, 1, film.layers.length * rh);
    }
    if (cw < 12) return;
    ctx.save();
    ctx.translate(x + 5, PAD.top - 12);
    ctx.rotate(-Math.PI / 3);
    ctx.fillStyle = '#7482a0';
    const label = domain.length > 18 ? `${domain.slice(0, 17)}…` : domain;
    ctx.fillText(label, 0, 0);
    ctx.restore();
  });
  ctx.restore();

  // Tiles.
  for (const id of cells) {
    const meta = film.cells[id];
    if (!meta || hiddenLayers.has(meta.layer)) continue;
    const rect = cellRect(state, film, meta);
    if (!rect) continue;
    const from = metricOf(ca.get(id) || [0, 0, 0, 0], metric);
    const to = metricOf(cb.get(id) || [0, 0, 0, 0], metric);
    const value = lerp(from, to, frac);
    if (value <= 0 && !changes.has(id)) continue;
    const rgb = heat(value, max);
    ctx.fillStyle = css(rgb);
    ctx.globalAlpha = value > 0 ? 0.95 : 0.15;
    ctx.beginPath();
    ctx.roundRect(rect.x, rect.y, rect.w, rect.h, Math.min(4, rect.w / 4));
    ctx.fill();
    ctx.globalAlpha = 1;

    // Heat map: recent activity glows warm and cools over the next frames.
    const hot = cellHeat(state, id, i, next, frac);
    if (hot > 0.01 && value > 0) {
      ctx.fillStyle = `rgba(255,${Math.round(190 - 110 * hot)},64,${0.8 * hot})`;
      ctx.beginPath();
      ctx.roundRect(rect.x, rect.y, rect.w, rect.h, Math.min(4, rect.w / 4));
      ctx.fill();
    }

    // The tile's fill height is its size relative to the row's largest tile;
    // colour is shared across the whole film so rows stay comparable.
    if (rect.h > 12 && rect.w > 8 && value > 0) {
      ctx.fillStyle = 'rgba(255,255,255,0.13)';
      ctx.fillRect(rect.x + 1, rect.y + rect.h - 3, rect.w - 2, 2);
    }

    const change = changes.get(id);
    if (change) {
      const pulse = Math.exp(-frac * 4.2);
      const strength = Math.min(1, (change[2] + change[3]) / 80);
      ctx.strokeStyle = `rgba(255,122,92,${(0.25 + strength * 0.75) * pulse})`;
      ctx.lineWidth = 2;
      ctx.strokeRect(rect.x - 1, rect.y - 1, rect.w + 2, rect.h + 2);
      ctx.fillStyle = `rgba(255,122,92,${0.2 * pulse})`;
      ctx.fillRect(rect.x, rect.y, rect.w * Math.min(1, 0.12 + strength), 3);
    }
  }

  // Call arrows, drawn as short curved strokes between cell centres.
  const edges = new Map(a.edges.map((e) => [e[0] * film.cells.length + e[1], e[2]]));
  const nextEdges = new Map(b.edges.map((e) => [e[0] * film.cells.length + e[1], e[2]]));
  let maxWeight = 1;
  for (const edge of a.edges) if (edge[2] > maxWeight) maxWeight = edge[2];
  for (const edge of b.edges) if (edge[2] > maxWeight) maxWeight = edge[2];
  ctx.lineWidth = 1;
  for (const key of new Set([...edges.keys(), ...nextEdges.keys()])) {
    const fromId = Math.floor(key / film.cells.length);
    const toId = key % film.cells.length;
    if (hiddenLayers.has(film.cells[fromId]?.layer) || hiddenLayers.has(film.cells[toId]?.layer)) continue;
    const p = cellRect(state, film, film.cells[fromId]);
    const q = cellRect(state, film, film.cells[toId]);
    if (!p || !q) continue;
    const w = lerp(edges.get(key) || 0, nextEdges.get(key) || 0, frac);
    if (w <= 0) continue;
    ctx.strokeStyle = `rgba(219,230,255,${0.08 + 0.42 * (w / maxWeight)})`;
    ctx.beginPath();
    ctx.moveTo(p.x + p.w, p.y + p.h / 2);
    ctx.quadraticCurveTo((p.x + q.x) / 2, Math.min(p.y, q.y) - 8, q.x, q.y + q.h / 2);
    ctx.stroke();
  }

  // Frame totals.
  ctx.fillStyle = '#7482a0';
  ctx.font = '11px -apple-system, sans-serif';
  ctx.textAlign = 'left';
  ctx.textBaseline = 'alphabetic';
  ctx.fillText(
    `${a.totals.symbols} symboles · ${a.totals.loc} L · ${a.totals.complexity} complexité · ${a.totals.edges} liens`,
    PAD.left,
    height - 12,
  );
  ctx.textAlign = 'right';
  ctx.fillText(
    metric === 'loc' ? 'taille = lignes de code' : metric === 'complexity' ? 'taille = complexité' : 'taille = symboles',
    width - PAD.right,
    height - 12,
  );
}

export function hitTest(state, x, y) {
  const meta = state.film.cells[state.hoverCell];
  if (meta) {
    const rect = cellRect(state, state.film, meta);
    if (rect && x >= rect.x && x <= rect.x + rect.w && y >= rect.y && y <= rect.y + rect.h) return { kind: 'cell', index: state.hoverCell };
  }
  const { cw, column } = layout(state);
  if (y >= 0 && y < PAD.top) {
    const col = Math.floor((x - PAD.left) / cw);
    if (col >= 0 && col < state.film.domains.length) return { kind: 'domain', index: col };
  }
  return null;
}

export function cellAt(state, x, y) {
  const { cw, rh } = layout(state);
  const col = Math.floor((x - PAD.left) / cw);
  const r = Math.floor((y - PAD.top) / rh);
  if (col < 0 || col >= state.film.domains.length || r < 0 || r >= state.film.layers.length) return -1;
  const domain = state.film.domains[col];
  const layer = state.film.layers[r].id;
  return state.film.cells.findIndex((c) => c.domain === domain && c.layer === layer);
}

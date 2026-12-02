//! Player: one frame stream, two views. Plain ES modules and Canvas, no build
//! step: the Rust binary serves these files as-is.

import { draw as drawMatrix, cellAt, hitTest as hitMatrix, frameAt } from './matrix.js';
import { draw as drawGraph, hitTest as hitGraph } from './graph.js';
import { domainColor, heat, css, buildHeat } from './scale.js';

const canvas = document.querySelector('#scene');
const ctx = canvas.getContext('2d', { alpha: false });
const tooltip = document.querySelector('#tooltip');
const loading = document.querySelector('#loading');
const playButton = document.querySelector('#play');
const counter = document.querySelector('#counter');
const track = document.querySelector('#track');
const ticks = document.querySelector('#ticks');
const speed = document.querySelector('#speed');
const legend = document.querySelector('#legend');
const repo = document.querySelector('#repo');
const date = document.querySelector('#date');
const subject = document.querySelector('#subject');
const meta = document.querySelector('#meta');

const state = {
  ctx,
  film: null,
  view: 'matrix',
  metric: 'symbols',
  t: 0,
  playing: true,
  speed: 1,
  hiddenLayers: new Set(),
  width: 0,
  height: 0,
  now: 0,
  hoverCell: -1,
  pointer: null,
};

const FPS = 1.4;

function resize() {
  const dpr = Math.min(2, window.devicePixelRatio || 1);
  const rect = canvas.getBoundingClientRect();
  state.width = rect.width;
  state.height = rect.height;
  canvas.width = Math.round(rect.width * dpr);
  canvas.height = Math.round(rect.height * dpr);
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
}

function indexOfCell(film, layer, domain) {
  return film.cells.findIndex((c) => c.layer === layer && c.domain === domain);
}

function cellValues(film, index) {
  const { i, next, frac } = frameAt(film, state.t);
  const read = (frame) => frame.cells.find((c) => c[0] === index) || [index, 0, 0, 0];
  const a = read(film.frames[i]);
  const b = read(film.frames[next]);
  const mix = (k) => a[k] + (b[k] - a[k]) * frac;
  return {
    symbols: Math.round(mix(1)),
    loc: Math.round(mix(2)),
    complexity: Math.round(mix(3)),
    changed: film.frames[i].changed.find((c) => c[0] === index),
  };
}

function domainTotals(film, domainIndex) {
  const { i, next, frac } = frameAt(film, state.t);
  const domain = film.domains[domainIndex];
  const read = (frame) => {
    let symbols = 0;
    let loc = 0;
    for (const cell of frame.cells) {
      if (film.cells[cell[0]]?.domain === domain) {
        symbols += cell[1];
        loc += cell[2];
      }
    }
    return { symbols, loc };
  };
  const a = read(film.frames[i]);
  const b = read(film.frames[next]);
  return {
    symbols: Math.round(a.symbols + (b.symbols - a.symbols) * frac),
    loc: Math.round(a.loc + (b.loc - a.loc) * frac),
  };
}

function showTooltip(x, y) {
  const film = state.film;
  if (!film || !state.pointer) return;
  const hit = state.view === 'matrix'
    ? hitMatrix(state, x, y) || (() => {
        const index = cellAt(state, x, y);
        return index < 0 ? null : { kind: 'cell', index };
      })()
    : hitGraph(state, x, y);
  if (!hit) {
    tooltip.hidden = true;
    state.hoverCell = -1;
    return;
  }
  let html = '';
  if (hit.kind === 'cell') {
    const cell = film.cells[hit.index];
    const values = cellValues(film, hit.index);
    html = `<div class="cell">${cell.domain}</div><div class="layer">${cell.layer}</div><dl>
      <dt>Symboles</dt><dd>${values.symbols}</dd>
      <dt>Lignes</dt><dd>${values.loc}</dd>
      <dt>Complexité</dt><dd>${values.complexity}</dd>
      ${values.changed ? `<dt class="hot">Modifié</dt><dd class="hot">${values.changed[1]} fichier${values.changed[1] > 1 ? 's' : ''} · +${values.changed[2]} / −${values.changed[3]}</dd>` : ''}
    </dl>`;
    state.hoverCell = hit.index;
  } else {
    const domain = film.domains[hit.index];
    const values = domainTotals(film, hit.index);
    html = `<div class="cell" style="color:${domainColor(hit.index)}">${domain}</div><div class="layer">domain</div><dl>
      <dt>Symboles</dt><dd>${values.symbols}</dd>
      <dt>Lignes</dt><dd>${values.loc}</dd>
    </dl>`;
    state.hoverCell = -1;
  }
  tooltip.innerHTML = html;
  tooltip.hidden = false;
  const tw = tooltip.offsetWidth;
  const th = tooltip.offsetHeight;
  tooltip.style.left = `${Math.min(state.width - tw - 8, x + 14)}px`;
  tooltip.style.top = `${Math.max(4, Math.min(state.height - th - 8, y + 14))}px`;
}

function updateHud() {
  const film = state.film;
  if (!film) return;
  const { i } = frameAt(film, state.t);
  const frame = film.frames[i];
  date.textContent = frame.date.slice(0, 10);
  subject.textContent = frame.subject;
  repo.textContent = `${film.repo} · ${film.language}`;
  meta.textContent = `${frame.sha.slice(0, 7)} · ${frame.commits} commit${frame.commits > 1 ? 's' : ''} · ${frame.files} fichiers · ${film.frames.length} images`;
  counter.textContent = `${i + 1} / ${film.frames.length}`;
  playhead.style.left = `${(state.t / Math.max(1, film.frames.length - 1)) * 100}%`;
}

const playhead = document.querySelector('#playhead');

function render(now) {
  try {
    step(now);
  } catch (error) {
    console.error(error);
  }
  requestAnimationFrame(render);
}

function step(now) {
  state.now = now;
  if (state.film) {
    if (state.playing) {
      state.t += (now - (render.last || now)) / 1000 * FPS * state.speed;
      render.last = now;
      if (state.t >= state.film.frames.length - 1) {
        state.t = state.film.frames.length - 1;
        state.playing = false;
        playButton.textContent = '▶';
      }
    } else {
      render.last = now;
    }
    ctx.fillStyle = '#080b12';
    ctx.fillRect(0, 0, state.width, state.height);
    if (state.view === 'matrix') drawMatrix(state);
    else drawGraph(state);
    updateHud();
    if (state.pointer) showTooltip(state.pointer.x, state.pointer.y);
  }
}

function setView(view) {
  state.view = view;
  for (const button of document.querySelectorAll('#views button')) {
    button.classList.toggle('active', button.dataset.view === view);
  }
  tooltip.hidden = true;
}

function buildTicks(film) {
  ticks.replaceChildren();
  const span = Math.max(1, film.frames.length - 1);
  film.frames.forEach((frame, i) => {
    const tick = document.createElement('div');
    tick.className = i === 0 || i === span ? 'tick big' : 'tick';
    tick.style.left = `${(i / span) * 100}%`;
    tick.style.height = `${3 + Math.min(9, Math.log2(1 + frame.files) * 2)}px`;
    tick.title = `${frame.short} ${frame.subject}`;
    ticks.append(tick);
  });
}

function buildLegend(film) {
  legend.replaceChildren();
  film.layers.forEach((layer, i) => {
    const button = document.createElement('button');
    button.innerHTML = `<span class="dot" style="color:${['#7aa2f7', '#73daca', '#9ece6a', '#e0af68', '#f7768e', '#bb9af7'][i % 6]}"></span>${layer.label}`;
    button.addEventListener('click', () => {
      if (state.hiddenLayers.has(layer.id)) state.hiddenLayers.delete(layer.id);
      else state.hiddenLayers.add(layer.id);
      button.classList.toggle('off', state.hiddenLayers.has(layer.id));
    });
    legend.append(button);
  });
  const metric = document.createElement('button');
  metric.id = 'metric';
  metric.title = 'Changer la taille des cellules (M)';
  metric.textContent = 'taille : symboles';
  metric.addEventListener('click', cycleMetric);
  legend.append(metric);
}

function cycleMetric() {
  const order = ['symbols', 'loc', 'complexity'];
  const labels = { symbols: 'symboles', loc: 'lignes', complexity: 'complexité' };
  state.metric = order[(order.indexOf(state.metric) + 1) % order.length];
  document.querySelector('#metric').textContent = `taille : ${labels[state.metric]}`;
}

function scrub(event) {
  const rect = track.getBoundingClientRect();
  const ratio = Math.max(0, Math.min(1, (event.clientX - rect.left) / rect.width));
  state.t = ratio * (state.film.frames.length - 1);
  updateHud();
}

async function start() {
  try {
    const response = await fetch('film.json');
    if (!response.ok) throw new Error(`HTTP ${response.status}`);
    state.film = await response.json();
  } catch (error) {
    loading.textContent = `impossible de charger film.json : ${error.message}`;
    return;
  }
  const film = state.film;
  if (!film.frames?.length) {
    loading.textContent = 'film vide';
    return;
  }
  loading.hidden = true;
  state.heat = buildHeat(film);
  resize();
  buildTicks(film);
  buildLegend(film);
  setView('matrix');

  playButton.addEventListener('click', () => {
    state.playing = !state.playing;
    playButton.textContent = state.playing ? '❚❚' : '▶';
  });
  document.querySelector('#prev').addEventListener('click', () => {
    state.t = Math.max(0, Math.floor(state.t) - 1);
    state.playing = false;
    playButton.textContent = '▶';
  });
  document.querySelector('#next').addEventListener('click', () => {
    state.t = Math.min(film.frames.length - 1, Math.floor(state.t) + 1);
    state.playing = false;
    playButton.textContent = '▶';
  });
  speed.addEventListener('change', () => {
    state.speed = Number(speed.value);
    speed.blur();
  });
  for (const button of document.querySelectorAll('#views button')) {
    button.addEventListener('click', () => setView(button.dataset.view));
  }

  let dragging = false;
  track.addEventListener('pointerdown', (event) => {
    dragging = true;
    track.setPointerCapture(event.pointerId);
    scrub(event);
  });
  track.addEventListener('pointermove', (event) => { if (dragging) scrub(event); });
  track.addEventListener('pointerup', () => { dragging = false; });

  canvas.addEventListener('pointermove', (event) => {
    const rect = canvas.getBoundingClientRect();
    state.pointer = { x: event.clientX - rect.left, y: event.clientY - rect.top };
  });
  canvas.addEventListener('pointerleave', () => {
    state.pointer = null;
    tooltip.hidden = true;
  });

  window.addEventListener('resize', resize);
  window.addEventListener('keydown', (event) => {
    if (event.target instanceof HTMLSelectElement || event.metaKey || event.ctrlKey || event.altKey) return;
    if (event.key === ' ') {
      event.preventDefault();
      playButton.click();
    } else if (event.key === 'ArrowLeft') {
      document.querySelector('#prev').click();
    } else if (event.key === 'ArrowRight') {
      document.querySelector('#next').click();
    } else if (event.key.toLowerCase() === 'm') {
      cycleMetric();
    } else if (event.key === '1') {
      setView('matrix');
    } else if (event.key === '2') {
      setView('graph');
    }
  });

  requestAnimationFrame(render);
}

start();

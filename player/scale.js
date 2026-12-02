//! Colour scale shared by the two views. A cell's size is its symbol count
//! (or LOC / complexity, depending on the chosen metric); recent changes are
//! overlaid as a warm pulse.

const PALETTE = [
  [18, 26, 42],
  [24, 48, 84],
  [26, 78, 124],
  [34, 112, 144],
  [60, 144, 132],
  [131, 166, 96],
  [220, 172, 78],
  [234, 112, 66],
];

export function heat(value, max) {
  if (!max || value <= 0) return PALETTE[0];
  const t = Math.min(1, Math.sqrt(value / max));
  const pos = t * (PALETTE.length - 1);
  const i = Math.floor(pos);
  const f = pos - i;
  const a = PALETTE[i];
  const b = PALETTE[Math.min(i + 1, PALETTE.length - 1)];
  return [
    Math.round(a[0] + (b[0] - a[0]) * f),
    Math.round(a[1] + (b[1] - a[1]) * f),
    Math.round(a[2] + (b[2] - a[2]) * f),
  ];
}

// Share of a cell's heat kept from one frame to the next.
export const HEAT_DECAY = 0.78;

/// Per-frame, per-cell "recent activity" in [0, 1]. A change heats a cell in
/// proportion to the lines touched; without further changes it cools by
/// HEAT_DECAY at every frame.
export function buildHeat(film) {
  let previous = new Float32Array(film.cells.length);
  return film.frames.map((frame) => {
    const heat = previous.map((h) => h * HEAT_DECAY);
    for (const [cell, , added, deleted] of frame.changed) {
      heat[cell] = Math.max(heat[cell], Math.min(1, 0.3 + (added + deleted) / 150));
    }
    previous = heat;
    return heat;
  });
}

export function cellHeat(state, cell, i, next, frac) {
  const a = state.heat[i][cell];
  const b = state.heat[next][cell];
  return a + (b - a) * frac;
}

export function css(rgb) {
  return `rgb(${rgb[0]},${rgb[1]},${rgb[2]})`;
}

export const DOMAIN_COLORS = [
  '#7aa2f7', '#e0af68', '#9ece6a', '#f7768e', '#bb9af7',
  '#7dcfff', '#ff9e64', '#73daca', '#c0caf5', '#e6a4c8',
];

export function domainColor(i) {
  return DOMAIN_COLORS[i % DOMAIN_COLORS.length];
}

export const LAYER_COLORS = [
  '#7aa2f7', '#73daca', '#9ece6a', '#e0af68', '#f7768e', '#bb9af7',
];

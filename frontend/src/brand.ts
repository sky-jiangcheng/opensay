/**
 * OpenSay brand mark: an open mouth that is also a speech bubble.
 *
 * The mouth has a small bubble tail on the lower lip, so it reads as
 * "open your mouth and say it" — a talking mouth with a wink.
 * The mark is fully self-contained (tile + mouth), so the same SVG is the
 * single source of truth for the in-app logo and the exported app icons.
 *
 * The lips are deliberately bold and plump — a full cupid's bow, a deep
 * open cavity and a rounded speech-bubble tail — for a bold, exaggerated,
 * American-style mark rather than a quiet, minimal one.
 */

/** Tile background: warm ivory, deliberately flat (no glossy gradient). */
const TILE = '#F3EDE1';
const TILE_EDGE = '#3B2A1E';
/** Lips: bold clay-red, matching the UI accent. */
const LIP_TOP = '#E05A3C';
const LIP_BOTTOM = '#C2442A';
const CAVITY = '#3A1C15';
const TEETH = '#FFFDF8';
const TONGUE = '#EF8A6E';

/**
 * Vertical lift applied to the mouth inside the tile.
 * The raw paths sit at y 25..56 (the bubble tail pulls the bbox down), which
 * leaves the mark sitting low; lifting by 8.5 puts the optical mass slightly
 * above the geometric centre, so the mark reads as centred.
 */
const LIFT = -8.5;

/**
 * Outer lip silhouette: a plump upper lip with a pronounced cupid's bow,
 * a full lower lip, and a rounded speech-bubble tail at the lower right.
 */
const LIPS =
  'M11 32C15 26.5 20.5 23.2 25.5 25' +
  'C28.5 26.2 30.5 27.2 32 27.5C33.5 27.2 35.5 26.2 38.5 25' +
  'C43.5 23.2 49 26.5 53 32C53.3 36.8 53.3 40.8 52.5 44.5' +
  'C51.8 47.2 50.5 48.8 49 49.5C50 51 50.8 52.5 51 54' +
  'C51.1 55 50.7 55.8 49.7 55.8C48.7 55.8 48.3 55 48.2 54' +
  'C47.7 52.5 46.7 51 45.5 50C40 51.4 34 52.5 32 52.5' +
  'C30 52.5 24 51.4 20 50.2C16 49.2 12.5 46.5 11 43.5' +
  'C10.6 39.5 10.6 35.5 11 32Z';

/** The dark mouth opening: a tall, sensuous cavity with a deep cupid's-bow dip. */
const MOUTH =
  'M15 30C19 28.5 23 28.2 26 31' +
  'C29 33.5 30.5 34.5 32 34.5C33.5 34.5 35 33.5 38 31' +
  'C41 28.2 45 28.5 49 30C49 42 46.5 48 32 50' +
  'C17.5 48 15 42 15 30Z';

/** Standalone SVG (with xmlns) used to rasterize the app icons. */
export const BRAND_SVG = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64" width="1024" height="1024">
  <defs>
    <linearGradient id="os-lip" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="${LIP_TOP}"/>
      <stop offset="1" stop-color="${LIP_BOTTOM}"/>
    </linearGradient>
    <clipPath id="os-mouth"><path d="${MOUTH}"/></clipPath>
  </defs>
  <rect width="64" height="64" rx="14" fill="${TILE}"/>
  <rect x=".5" y=".5" width="63" height="63" rx="13.5" fill="none" stroke="${TILE_EDGE}" stroke-opacity=".1"/>
  <g transform="translate(0 ${LIFT})">
    <path d="${LIPS}" fill="url(#os-lip)"/>
    <path d="${MOUTH}" fill="${CAVITY}"/>
    <g clip-path="url(#os-mouth)">
      <rect x="18" y="31" width="28" height="4.5" rx="2.2" fill="${TEETH}"/>
      <path d="M25 32v3M32 31.6v3.4M39 32v3" stroke="${CAVITY}" stroke-opacity=".2" stroke-width="1" stroke-linecap="round"/>
      <ellipse cx="32" cy="43.5" rx="11" ry="6" fill="${TONGUE}"/>
      <path d="M32 38.5v5" stroke="${CAVITY}" stroke-opacity=".18" stroke-width="1.1" stroke-linecap="round"/>
    </g>
    <path d="M16 27c5-2.2 10-3.4 16-3.4s11 1.2 16 3.4" fill="none" stroke="#FFF" stroke-opacity=".3" stroke-width="1.4" stroke-linecap="round"/>
  </g>
</svg>
`;

/** Inline mark for the UI. Gradient/clip ids are namespaced to stay unique. */
export function brandMark(className = ''): string {
  const classes = ['brand-svg', className].filter(Boolean).join(' ');
  const id = `os-${Math.random().toString(36).slice(2, 8)}`;
  return `<svg class="${classes}" viewBox="0 0 64 64" role="img" aria-label="OpenSay">
    <defs>
      <linearGradient id="${id}-lip" x1="0" y1="0" x2="0" y2="1">
        <stop offset="0" stop-color="${LIP_TOP}"/>
        <stop offset="1" stop-color="${LIP_BOTTOM}"/>
      </linearGradient>
      <clipPath id="${id}-mouth"><path d="${MOUTH}"/></clipPath>
    </defs>
    <rect width="64" height="64" rx="14" fill="${TILE}"/>
    <rect x=".5" y=".5" width="63" height="63" rx="13.5" fill="none" stroke="${TILE_EDGE}" stroke-opacity=".1"/>
    <g transform="translate(0 ${LIFT})">
      <path d="${LIPS}" fill="url(#${id}-lip)"/>
      <path d="${MOUTH}" fill="${CAVITY}"/>
      <g clip-path="url(#${id}-mouth)">
        <rect x="18" y="31" width="28" height="4.5" rx="2.2" fill="${TEETH}"/>
        <path d="M25 32v3M32 31.6v3.4M39 32v3" stroke="${CAVITY}" stroke-opacity=".2" stroke-width="1" stroke-linecap="round"/>
        <ellipse cx="32" cy="43.5" rx="11" ry="6" fill="${TONGUE}"/>
        <path d="M32 38.5v5" stroke="${CAVITY}" stroke-opacity=".18" stroke-width="1.1" stroke-linecap="round"/>
      </g>
      <path d="M16 27c5-2.2 10-3.4 16-3.4s11 1.2 16 3.4" fill="none" stroke="#FFF" stroke-opacity=".3" stroke-width="1.4" stroke-linecap="round"/>
    </g>
  </svg>`;
}

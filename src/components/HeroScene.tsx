import React from 'react';

// Kod ile çizilen bloklu manzara; tema rengini kullanır, görsel dosyası gerektirmez.
const BLOCK = 28;
const COLS = 40;
const ROWS = 12;

function ridge(heights: number[]): string {
  let d = `M0 ${ROWS * BLOCK}`;
  for (let x = 0; x < COLS; x++) {
    const y = (ROWS - heights[x % heights.length]) * BLOCK;
    d += ` V${y} H${(x + 1) * BLOCK}`;
  }
  return `${d} V${ROWS * BLOCK} Z`;
}

const FAR = ridge([5, 5, 6, 6, 7, 8, 8, 7, 6, 6, 5, 4, 4, 5, 6, 7, 7, 9, 9, 8]);
const MID = ridge([3, 3, 3, 4, 4, 5, 5, 4, 3, 2, 2, 3, 3, 4, 6, 6, 5, 4, 4, 3, 3, 2, 2]);
const NEAR = ridge([2, 2, 1, 1, 1, 1, 2, 2, 3, 3, 2, 1, 1]);
const STARS = [
  [90, 40], [210, 95], [330, 30], [455, 70], [560, 25], [640, 105], [760, 55], [1010, 35], [1070, 110],
];

export const HeroScene: React.FC = () => (
  <svg
    aria-hidden="true"
    className="absolute inset-0 w-full h-full"
    viewBox={`0 0 ${COLS * BLOCK} ${ROWS * BLOCK}`}
    preserveAspectRatio="xMidYMax slice"
    shapeRendering="crispEdges"
  >
    {STARS.map(([x, y]) => (
      <rect key={`${x}-${y}`} x={x} y={y} width="4" height="4" fill="#fff" opacity="0.5" />
    ))}
    <rect x="882" y="46" width="64" height="64" fill="var(--accent-bright)" opacity="0.85" />
    <path d={FAR} fill="var(--accent-deep)" opacity="0.28" />
    <path d={MID} fill="var(--accent-deep)" opacity="0.45" />
    <path d={NEAR} fill="var(--bg-base)" opacity="0.9" />
  </svg>
);

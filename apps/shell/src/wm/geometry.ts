/**
 * Géométrie du WM — fonctions pures (testables hors DOM).
 * Conventions : origine en haut-gauche du workarea ; y inclus la menubar.
 */

export interface Bounds { x: number; y: number; w: number; h: number }
export interface Size { w: number; h: number }
export interface Point { x: number; y: number }

/** Workarea disponible : sous la menubar (36 px), au-dessus du dock (~84 px). */
export const MENUBAR_H = 36;
export const DOCK_RESERVE = 84;
/** Seuil (px) de déclenchement du snap en drag de titre. */
export const SNAP_THRESHOLD = 24;
/** Seuil haut (px) : maximiser. */
export const SNAP_TOP_THRESHOLD = 12;
/** Marge minimale entre fenêtre et bord du workarea. */
export const EDGE_MARGIN = 8;

export type SnapZone = 'none' | 'maximize' | 'left' | 'right';

/** Bornes une fenêtre : minSize respecté, fit dans le workarea, position ≥ 0. */
export function clampBounds(b: Bounds, min: Size, work: Bounds): Bounds {
  const w = Math.max(min.w, Math.min(b.w, work.w));
  const h = Math.max(min.h, Math.min(b.h, work.h));
  const x = Math.max(work.x, Math.min(b.x, work.x + work.w - w));
  const y = Math.max(work.y, Math.min(b.y, work.y + work.h - h));
  return { x, y, w, h };
}

/** Zone de snap déduite de la position du pointeur pendant un drag. */
export function snapZoneAt(p: Point, viewport: { w: number; h: number }): SnapZone {
  if (p.y <= SNAP_TOP_THRESHOLD) return 'maximize';
  if (p.x <= SNAP_THRESHOLD) return 'left';
  if (p.x >= viewport.w - SNAP_THRESHOLD) return 'right';
  return 'none';
}

/** Bounds résultantes d'un snap (dans le workarea). */
export function snapBounds(zone: SnapZone, work: Bounds): Bounds | null {
  switch (zone) {
    case 'maximize':
      return { x: work.x, y: work.y, w: work.w, h: work.h };
    case 'left':
      return { x: work.x, y: work.y, w: Math.floor(work.w / 2) - EDGE_MARGIN, h: work.h };
    case 'right':
      return {
        x: work.x + Math.ceil(work.w / 2) + EDGE_MARGIN,
        y: work.y,
        w: Math.floor(work.w / 2) - EDGE_MARGIN,
        h: work.h,
      };
    default:
      return null;
  }
}

/** Décale une fenêtre en drag (position non bornée pendant le geste ;
 *  clampBounds s'applique au dépôt). */
export function dragBounds(start: Bounds, delta: Point): Bounds {
  return { x: start.x + delta.x, y: start.y + delta.y, w: start.w, h: start.h };
}

/** Redimensionnement par un bord/corner. `edge` ∈ n,s,e,w,ne,nw,se,sw. */
export function resizeBounds(
  start: Bounds, edge: string, delta: Point, min: Size, work: Bounds
): Bounds {
  let { x, y, w, h } = start;
  const dx = delta.x;
  const dy = delta.y;
  if (edge.includes('e')) w = start.w + dx;
  if (edge.includes('s')) h = start.h + dy;
  if (edge.includes('w')) {
    w = start.w - dx;
    x = start.x + dx;
  }
  if (edge.includes('n')) {
    h = start.h - dy;
    y = start.y + dy;
  }
  // Clamp min : on garde l'ancre opposée fixe.
  if (w < min.w) {
    if (edge.includes('w')) x = start.x + start.w - min.w;
    w = min.w;
  }
  if (h < min.h) {
    if (edge.includes('n')) y = start.y + start.h - min.h;
    h = min.h;
  }
  // Clamp max dans le workarea (ancre opposée fixe).
  const maxW = work.x + work.w - x;
  const maxH = work.y + work.h - y;
  if (w > maxW) {
    if (edge.includes('w')) x = work.x;
    w = Math.max(min.w, maxW);
  }
  if (h > maxH) {
    if (edge.includes('n')) y = work.y;
    h = Math.max(min.h, maxH);
  }
  return clampBounds({ x, y, w, h }, min, work);
}

/** Position de cascade pour une nouvelle fenêtre (décalage modéré). */
export function cascadeOrigin(n: number, work: Bounds, size: Size): Point {
  const step = 28;
  const maxOff = Math.max(0, Math.min(8, Math.floor((work.w - size.w - EDGE_MARGIN * 2) / step)));
  const off = n % (maxOff + 1);
  return {
    x: work.x + EDGE_MARGIN + 40 + off * step,
    y: work.y + EDGE_MARGIN + 20 + off * step,
  };
}

/** Bounds de restauration validées (session.json) : app connue + bornes clampées. */
export function validateRestoreBounds(b: unknown, min: Size, work: Bounds): Bounds | null {
  if (!b || typeof b !== 'object') return null;
  const o = b as Record<string, unknown>;
  const nums = [o.x, o.y, o.w, o.h];
  if (!nums.every((v) => typeof v === 'number' && Number.isFinite(v))) return null;
  return clampBounds({ x: o.x as number, y: o.y as number, w: o.w as number, h: o.h as number }, min, work);
}
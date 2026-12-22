/**
 * The orb's geometry (ui/orb.tsx): for a state, a size in CSS px and a clock in seconds, the dots to paint.
 * Plain math with no DOM, so scripts/test-effects.mjs checks every frame is finite and inside the canvas.
 *
 * The look follows thinking-orbs by Jakub Antalik (MIT, libraries.dev): dots on a turning sphere, shaded
 * by depth, nearer dots larger and stronger. The code is ours: two states, the ones the app has a use for.
 */

/** A dot in canvas px: `z` from -1 (far) to 1 (near), `a` its opacity. */
export type Dot = { x: number; y: number; z: number; r: number; a: number };
/** A thread between two dots of the same frame (indexes into its dots), `a` its opacity. */
export type Link = { i: number; j: number; a: number };
export type OrbState = 'working' | 'composing';

type Project = (x: number, y: number, z: number) => [number, number, number];

/** A unit sphere turned by `yaw` about the vertical, tipped by `tilt` toward the viewer, drawn `scale` px wide from (cx, cy). */
function project(yaw: number, tilt: number, cx: number, cy: number, scale: number): Project {
    const cosY = Math.cos(yaw);
    const sinY = Math.sin(yaw);
    const cosT = Math.cos(tilt);
    const sinT = Math.sin(tilt);
    return (x, y, z) => {
        const x1 = x * cosY + z * sinY;
        const z1 = z * cosY - x * sinY;
        return [cx + x1 * scale, cy + (y * cosT - z1 * sinT) * scale, y * sinT + z1 * cosT];
    };
}

/** Dots grow slower than the orb, so a small orb keeps dots that read as dots (tuned at 20 px). */
const dotScale = (size: number) => (size / 20) ** 0.6;
const near = (z: number) => (z + 1) / 2;
/** A steady value in [0, 1) for a dot, so its size varies from its neighbours' but not from frame to frame. */
const grain = (n: number) => {
    const v = Math.sin(n * 12.9898) * 43758.5453;
    return v - Math.floor(v);
};

/** Three tilted orbits, each a faint path with particles running along it. */
function working(size: number, t: number): Dot[] {
    const c = size / 2;
    const at = project(t * 0.25, 0.35, c, c, c * 0.82);
    const rs = dotScale(size);
    const path = Math.round(10 + size * 0.3);
    const dots: Dot[] = [];
    for (let i = 0; i < 3; i++) {
        const node = (i * Math.PI * 2) / 3;
        const incline = 1.05;
        const cosN = Math.cos(node);
        const sinN = Math.sin(node);
        const cosI = Math.cos(incline);
        const sinI = Math.sin(incline);
        // A circle in the x-z plane, inclined about x, then turned to its node about y.
        const on = (theta: number) => {
            const x = Math.cos(theta);
            const z0 = Math.sin(theta);
            const y = -z0 * sinI;
            const z = z0 * cosI;
            return at(x * cosN + z * sinN, y, z * cosN - x * sinN);
        };
        for (let k = 0; k < path; k++) {
            const [x, y, z] = on((k / path) * Math.PI * 2);
            const d = near(z);
            dots.push({ x, y, z, r: (0.3 + 0.2 * d) * (0.75 + 0.95 * grain(i * 97 + k)) * rs, a: 0.18 + 0.24 * d });
        }
        const speed = (i % 2 ? -1 : 1) * (0.95 + 0.18 * i);
        for (let m = 0; m < 2; m++) {
            const [x, y, z] = on(t * speed + m * Math.PI + i);
            const d = near(z);
            dots.push({ x, y, z, r: (0.55 + 0.6 * d) * rs, a: 0.45 + 0.55 * d });
        }
    }
    return dots;
}

/** A band of lanes round the sphere, waving as it turns: a sash being written. */
function composing(size: number, t: number): Dot[] {
    const c = size / 2;
    const at = project(t * 0.55, 0.55 + 0.15 * Math.sin(t * 0.4), c, c, c * 0.86);
    const rs = dotScale(size);
    // Three close lanes riding the same wave read as one ribbon; lanes further apart than the wave cross and stripe.
    const lanes = 3;
    const segs = Math.round(10 + size * 0.5);
    const dots: Dot[] = [];
    for (let l = 0; l < lanes; l++) {
        const lane = (l - 1) * 0.16;
        for (let s = 0; s < segs; s++) {
            // Each lane half a step on from the last, so the dots run along the band, not across it.
            const lon = ((s + l * 0.5) / segs) * Math.PI * 2;
            const lat = lane + 0.32 * Math.sin(lon * 2 + t * 1.6);
            const cosLat = Math.cos(lat);
            const [x, y, z] = at(Math.cos(lon) * cosLat, Math.sin(lat), Math.sin(lon) * cosLat);
            const d = near(z);
            dots.push({ x, y, z, r: (0.3 + 0.6 * d) * rs, a: 0.25 + 0.75 * d });
        }
    }
    return dots;
}

const FRAMES: Record<OrbState, (size: number, t: number) => Dot[]> = { working, composing };

/** The dots of one frame, far to near (the order they paint in). */
export function frame(state: OrbState, size: number, t: number): Dot[] {
    return FRAMES[state](size, t).sort((a, b) => a.z - b.z);
}

/** How many neighbours a dot is threaded to, and how far a thread reaches (of the orb's size). */
const LINKS_PER_DOT = 2;
const LINK_REACH = 0.3;

/**
 * The threads of a frame: `working` ties each dot to its nearest neighbours, so the orbits read as a net that the
 * particles pull along. Fainter with length and depth; `composing` has none, its strip reads by its spacing.
 */
export function links(state: OrbState, size: number, dots: Dot[]): Link[] {
    if (state !== 'working') return [];
    const reach = size * LINK_REACH;
    const out: Link[] = [];
    const seen = new Set<number>();
    for (let i = 0; i < dots.length; i++) {
        const best: { j: number; d: number }[] = [];
        for (let j = 0; j < dots.length; j++) {
            if (j === i) continue;
            const d = Math.hypot(dots[i].x - dots[j].x, dots[i].y - dots[j].y);
            if (d > reach) continue;
            best.push({ j, d });
        }
        best.sort((a, b) => a.d - b.d);
        for (const { j, d } of best.slice(0, LINKS_PER_DOT)) {
            const key = Math.min(i, j) * dots.length + Math.max(i, j);
            if (seen.has(key)) continue;
            seen.add(key);
            out.push({ i, j, a: 0.55 * (1 - d / reach) * Math.min(dots[i].a, dots[j].a) });
        }
    }
    return out;
}

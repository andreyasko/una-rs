/**
 * A QR code for setting up two-factor (docs/web-member-settings.md, open
 * question 15): the `otpauth://` address una-rs answers, drawn in the page,
 * so the secret never leaves the answer it came in and no markup comes in
 * JSON. ISO/IEC 18004 in byte mode at error correction level M, any
 * version from 1 to 40, the mask chosen by the standard's penalty rules;
 * after Project Nayuki's reference design (MIT). Pure, with no imports:
 * scripts/test-settings.mjs runs it in Node.
 */

/** ECC codewords per block and blocks, by version, at level M. */
const ECC_PER_BLOCK = [0, 10, 16, 26, 18, 24, 16, 18, 22, 22, 26, 30, 22, 22, 24, 24, 28, 28, 26, 26, 26, 26, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28];
const BLOCKS = [0, 1, 1, 1, 2, 2, 4, 4, 4, 5, 5, 5, 8, 9, 9, 10, 10, 11, 13, 14, 16, 17, 17, 18, 20, 21, 23, 25, 26, 28, 29, 31, 33, 35, 37, 38, 40, 43, 45, 47, 49];
/** Level M's two bits in the format information. */
const LEVEL_M = 0;

const bit = (x: number, i: number) => ((x >>> i) & 1) !== 0;

/** Modules a version has for data and error correction, after its function patterns. */
function rawModules(ver: number): number {
    let n = (16 * ver + 128) * ver + 64;
    if (ver >= 2) {
        const align = Math.floor(ver / 7) + 2;
        n -= (25 * align - 10) * align - 55;
        if (ver >= 7) n -= 36;
    }
    return n;
}
const dataCodewords = (ver: number) => Math.floor(rawModules(ver) / 8) - ECC_PER_BLOCK[ver]! * BLOCKS[ver]!;

/** Multiplication in GF(2^8) over the QR polynomial. */
function mul(x: number, y: number): number {
    let z = 0;
    for (let i = 7; i >= 0; i--) {
        z = (z << 1) ^ ((z >>> 7) * 0x11d);
        z ^= ((y >>> i) & 1) * x;
    }
    return z & 0xff;
}
function divisor(degree: number): number[] {
    const out = new Array<number>(degree).fill(0);
    out[degree - 1] = 1;
    let root = 1;
    for (let i = 0; i < degree; i++) {
        for (let j = 0; j < degree; j++) {
            out[j] = mul(out[j]!, root);
            if (j + 1 < degree) out[j]! ^= out[j + 1]!;
        }
        root = mul(root, 0x02);
    }
    return out;
}
function remainder(data: readonly number[], div: readonly number[]): number[] {
    const out = new Array<number>(div.length).fill(0);
    for (const b of data) {
        const factor = b ^ out.shift()!;
        out.push(0);
        div.forEach((c, i) => (out[i]! ^= mul(c, factor)));
    }
    return out;
}

/** The data codewords with their error correction, interleaved as the symbol holds them. */
function codewords(data: readonly number[], ver: number): number[] {
    const blocks = BLOCKS[ver]!;
    const ecc = ECC_PER_BLOCK[ver]!;
    const raw = Math.floor(rawModules(ver) / 8);
    const short = blocks - (raw % blocks);
    const shortLen = Math.floor(raw / blocks);
    const div = divisor(ecc);
    const all: number[][] = [];
    for (let i = 0, k = 0; i < blocks; i++) {
        const dat = data.slice(k, k + shortLen - ecc + (i < short ? 0 : 1));
        k += dat.length;
        const block = [...dat, ...remainder(dat, div)];
        // Short blocks hold one data codeword fewer: a place kept, skipped when interleaving.
        if (i < short) block.splice(shortLen - ecc, 0, 0);
        all.push(block);
    }
    const out: number[] = [];
    for (let i = 0; i < all[0]!.length; i++) {
        all.forEach((block, j) => {
            if (i !== shortLen - ecc || j >= short) out.push(block[i]!);
        });
    }
    return out;
}

/** The symbol for `text` (UTF-8, byte mode): rows of modules, true for dark. Throws for more than version 40 holds. */
export function qrMatrix(text: string): boolean[][] {
    const bytes = [...new TextEncoder().encode(text)];
    let ver = 1;
    for (; ver <= 40; ver++) if (4 + (ver < 10 ? 8 : 16) + bytes.length * 8 <= dataCodewords(ver) * 8) break;
    if (ver > 40) throw new RangeError('too long for a QR code');
    // Mode, count, data; a terminator, to a byte, then the pad codewords.
    const bits: number[] = [];
    const put = (value: number, length: number) => {
        for (let i = length - 1; i >= 0; i--) bits.push((value >>> i) & 1);
    };
    put(0b0100, 4);
    put(bytes.length, ver < 10 ? 8 : 16);
    for (const b of bytes) put(b, 8);
    const capacity = dataCodewords(ver) * 8;
    put(0, Math.min(4, capacity - bits.length));
    put(0, (8 - (bits.length % 8)) % 8);
    for (let pad = 0xec; bits.length < capacity; pad ^= 0xec ^ 0x11) put(pad, 8);
    const data: number[] = [];
    for (let i = 0; i < bits.length; i += 8) data.push(bits.slice(i, i + 8).reduce((a, b) => (a << 1) | b, 0));

    const size = ver * 4 + 17;
    const modules = Array.from({ length: size }, () => new Array<boolean>(size).fill(false));
    const fixed = Array.from({ length: size }, () => new Array<boolean>(size).fill(false));
    const set = (x: number, y: number, dark: boolean) => {
        modules[y]![x] = dark;
        fixed[y]![x] = true;
    };
    // Timing, finders with their separators, alignment patterns.
    for (let i = 0; i < size; i++) {
        set(6, i, i % 2 === 0);
        set(i, 6, i % 2 === 0);
    }
    for (const [cx, cy] of [
        [3, 3],
        [size - 4, 3],
        [3, size - 4],
    ] as const) {
        for (let dy = -4; dy <= 4; dy++)
            for (let dx = -4; dx <= 4; dx++) {
                const x = cx + dx;
                const y = cy + dy;
                const d = Math.max(Math.abs(dx), Math.abs(dy));
                if (x >= 0 && x < size && y >= 0 && y < size) set(x, y, d !== 2 && d !== 4);
            }
    }
    const align: number[] = [];
    if (ver > 1) {
        const n = Math.floor(ver / 7) + 2;
        const step = Math.floor((ver * 8 + n * 3 + 5) / (n * 4 - 4)) * 2;
        align.push(6);
        for (let pos = size - 7; align.length < n; pos -= step) align.splice(1, 0, pos);
    }
    align.forEach((ax, i) =>
        align.forEach((ay, j) => {
            const last = align.length - 1;
            if ((i === 0 && j === 0) || (i === 0 && j === last) || (i === last && j === 0)) return;
            for (let dy = -2; dy <= 2; dy++) for (let dx = -2; dx <= 2; dx++) set(ax + dx, ay + dy, Math.max(Math.abs(dx), Math.abs(dy)) !== 1);
        }),
    );
    const format = (mask: number) => {
        const value = (LEVEL_M << 3) | mask;
        let rem = value;
        for (let i = 0; i < 10; i++) rem = (rem << 1) ^ ((rem >>> 9) * 0x537);
        const f = ((value << 10) | rem) ^ 0x5412;
        for (let i = 0; i <= 5; i++) set(8, i, bit(f, i));
        set(8, 7, bit(f, 6));
        set(8, 8, bit(f, 7));
        set(7, 8, bit(f, 8));
        for (let i = 9; i < 15; i++) set(14 - i, 8, bit(f, i));
        for (let i = 0; i < 8; i++) set(size - 1 - i, 8, bit(f, i));
        for (let i = 8; i < 15; i++) set(8, size - 15 + i, bit(f, i));
        set(8, size - 8, true);
    };
    format(0);
    if (ver >= 7) {
        let rem = ver;
        for (let i = 0; i < 12; i++) rem = (rem << 1) ^ ((rem >>> 11) * 0x1f25);
        const v = (ver << 12) | rem;
        for (let i = 0; i < 18; i++) {
            const a = size - 11 + (i % 3);
            const b = Math.floor(i / 3);
            set(a, b, bit(v, i));
            set(b, a, bit(v, i));
        }
    }
    // The codewords, in two-module columns from the bottom right, up and down by turns.
    const all = codewords(data, ver);
    let i = 0;
    for (let right = size - 1; right >= 1; right -= 2) {
        if (right === 6) right = 5;
        for (let vert = 0; vert < size; vert++) {
            for (let j = 0; j < 2; j++) {
                const x = right - j;
                const y = ((right + 1) & 2) === 0 ? size - 1 - vert : vert;
                if (!fixed[y]![x] && i < all.length * 8) {
                    modules[y]![x] = bit(all[i >>> 3]!, 7 - (i & 7));
                    i++;
                }
            }
        }
    }
    const masked = (mask: number) =>
        modules.map((row, y) =>
            row.map((dark, x) => {
                if (fixed[y]![x]) return dark;
                const flip = [(x + y) % 2, y % 2, x % 3, (x + y) % 3, (Math.floor(x / 3) + Math.floor(y / 2)) % 2, ((x * y) % 2) + ((x * y) % 3), (((x * y) % 2) + ((x * y) % 3)) % 2, (((x + y) % 2) + ((x * y) % 3)) % 2][mask] === 0;
                return dark !== flip;
            }),
        );
    let best: boolean[][] | null = null;
    let bestScore = Infinity;
    for (let mask = 0; mask < 8; mask++) {
        format(mask);
        const m = masked(mask);
        const score = penalty(m);
        if (score < bestScore) {
            bestScore = score;
            best = m;
        }
    }
    return best!;
}

/** The standard's penalty for a masked symbol: runs, blocks, finder-like patterns, balance. */
function penalty(m: boolean[][]): number {
    const size = m.length;
    let score = 0;
    const line = (get: (i: number) => boolean) => {
        let run = 1;
        for (let i = 1; i <= size; i++) {
            if (i < size && get(i) === get(i - 1)) run++;
            else {
                if (run >= 5) score += 3 + run - 5;
                run = 1;
            }
        }
        // Dark-light-dark-dark-dark-light-dark with four light modules on one side (the edge counts as light).
        const at = (i: number) => i >= 0 && i < size && get(i);
        for (let i = -4; i < size; i++) {
            const core = at(i) && !at(i + 1) && at(i + 2) && at(i + 3) && at(i + 4) && !at(i + 5) && at(i + 6);
            if (!core) continue;
            const before = !at(i - 1) && !at(i - 2) && !at(i - 3) && !at(i - 4);
            const after = !at(i + 7) && !at(i + 8) && !at(i + 9) && !at(i + 10);
            if (before || after) score += 40;
        }
    };
    for (let k = 0; k < size; k++) {
        line((i) => m[k]![i]!);
        line((i) => m[i]![k]!);
    }
    let dark = 0;
    for (let y = 0; y < size; y++) {
        for (let x = 0; x < size; x++) {
            if (m[y]![x]) dark++;
            if (x + 1 < size && y + 1 < size) {
                const c = m[y]![x];
                if (c === m[y]![x + 1] && c === m[y + 1]![x] && c === m[y + 1]![x + 1]) score += 3;
            }
        }
    }
    const total = size * size;
    score += (Math.ceil(Math.abs(dark * 20 - total * 10) / total) - 1) * 10;
    return score;
}

/** An SVG path of the dark modules, each a unit square, offset by the quiet zone (`margin` modules). */
export function qrPath(m: readonly (readonly boolean[])[], margin = 4): string {
    let d = '';
    m.forEach((row, y) => row.forEach((dark, x) => dark && (d += `M${x + margin} ${y + margin}h1v1h-1z`)));
    return d;
}

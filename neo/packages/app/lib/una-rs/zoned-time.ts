/**
 * Times as NEO's date picker holds them, "YYYY-MM-DD HH:MM": what a clock on the
 * wall shows in a time zone, the form's or else the device's. The picker writes
 * them back with ":00Z" at the end, which is not UTC, so the zone's letter is
 * never read here.
 */

const WALL = /^(\d{4})-(\d{2})-(\d{2}) (\d{2}):(\d{2})/;
const DAY = 24 * 3600_000;

const pad = (n: number) => String(n).padStart(2, '0');

/**
 * Digits only, read back out of `format`: Hermes has `format` with a `timeZone` on both platforms.
 * Throws for a zone the device doesn't know.
 */
function clock(zone: string): Intl.DateTimeFormat {
    return new Intl.DateTimeFormat('en-US', {
        timeZone: zone, hour12: false, year: 'numeric', month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit', second: '2-digit',
    });
}

/** Whether the device can tell the time in a zone: a name of the tz database, whole. */
export function isZone(zone: unknown): zone is string {
    if (typeof zone !== 'string' || !zone) return false;
    try {
        return Number.isFinite(shown(0, clock(zone)));
    } catch {
        return false;
    }
}

/** What a zone's clock shows at an instant, as if it were UTC, to the second. */
function shown(at: number, format: Intl.DateTimeFormat): number {
    const text = format.format(new Date(at));
    const [month, day, year, hour, minute, second] = (text.match(/\d+/g) ?? []).map(Number) as [number, number, number, number, number, number];
    // Midnight is 24 where `hour12: false` counts from 1; an engine that counts to twelve all the same says which half.
    const half = /([AP])\.?M/i.exec(text)?.[1]?.toUpperCase();
    const hours = half ? (hour % 12) + (half === 'P' ? 12 : 0) : hour % 24;
    return Date.UTC(year, month - 1, day, hours, minute, second);
}

/** An instant as the zone's clock shows it; '' for what isn't one. */
export function isoToWall(iso: unknown, zone?: string): string {
    if (typeof iso !== 'string' || !iso) return '';
    const at = new Date(iso);
    if (Number.isNaN(at.getTime())) return '';
    if (isZone(zone)) return new Date(shown(at.getTime(), clock(zone))).toISOString().slice(0, 16).replace('T', ' ');
    return `${at.getFullYear()}-${pad(at.getMonth() + 1)}-${pad(at.getDate())} ${pad(at.getHours())}:${pad(at.getMinutes())}`;
}

/**
 * The instant a zone's clock shows a time. As `Date` does in the device's zone: a time that comes
 * twice, when clocks go back, is the first, and one that is skipped, when they go forward, moves
 * on by what was skipped.
 */
export function wallToIso(value: string, zone?: string): string | undefined {
    const wall = WALL.exec(value);
    if (!wall) {
        const at = new Date(value);
        return Number.isNaN(at.getTime()) ? undefined : at.toISOString();
    }
    const [year, month, day, hour, minute] = wall.slice(1).map(Number) as [number, number, number, number, number];
    if (!isZone(zone)) return new Date(year, month - 1, day, hour, minute).toISOString();
    const format = clock(zone);
    const typed = Date.UTC(year, month - 1, day, hour, minute);
    // The zone's offsets on either side of a change, if there is one near.
    const [before, after] = [typed - DAY, typed + DAY].map((at) => shown(at, format) - at) as [number, number];
    const first = [typed - before, typed - after].filter((at) => shown(at, format) === typed).sort((a, b) => a - b)[0];
    return new Date(first ?? typed - before).toISOString();
}

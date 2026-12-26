/**
 * When an event is, as the guests' pages write it: in the event's own time zone, so an all-day event is on the day its
 * organizer chose wherever the reader or the server is. The twin of `day_in` and `moment` in
 * crates/una-web/src/public/render.rs, which must write the same.
 */

/** `2026-12-15 19:00` in `zone`, and the zone it is in: UTC for one the browser doesn't know. */
function local(at: string, zone: string | null | undefined): [string, string] {
    for (const timeZone of [zone || 'UTC', 'UTC']) {
        try {
            // Swedish writes a date as ISO 8601 does.
            return [new Intl.DateTimeFormat('sv-SE', { dateStyle: 'short', timeStyle: 'short', timeZone }).format(new Date(at)), timeZone];
        } catch {
            // Not a zone here, or not a date at all.
        }
    }
    return [at, 'UTC'];
}

/** The day of a timestamp where its event is (`2026-12-15`). */
export const dayIn = (at: string, zone: string | null | undefined): string => local(at, zone)[0].slice(0, 10);

/** The day and time, naming the zone they are in (`2026-12-15 19:00 Europe/Berlin`). */
export const moment = (at: string, zone: string | null | undefined): string => local(at, zone).join(' ');

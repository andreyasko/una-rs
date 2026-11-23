/**
 * Settings' decisions (docs/web-member-settings.md): what the checkup says,
 * what the confirm dialog offers an account, the providers' rows on Sign-in
 * and security with their warnings, a session's device by its user agent,
 * the recovery codes' file, how long a confirmation has left. Worked out
 * from what `/me`, discovery and the providers' list already hold: nothing
 * here asks una-rs anything. Pure, with no imports, so
 * scripts/test-settings.mjs runs it in Node.
 */

/** What these need of `/me`'s account. */
export type AccountLike = { email: string; email_verified: boolean; two_factor: boolean; has_password: boolean; recovery_codes_left?: number | null };
export type MeLike = { account: AccountLike; permissions: readonly string[]; confirmed_until?: string | null };
/** A link to a provider, as `GET /me/external-identities` lists it. */
export type Link = {
    provider: string;
    name: string;
    offered: boolean;
    email: string | null;
    email_verified: boolean;
    vouches: boolean;
    can_remove: boolean;
    created_at: string;
    last_used_at: string;
};
/** How the site signs people in (discovery's `sign_in`). */
export type Ways = { password: boolean; providers: readonly { id: string; name: string }[] };

// ---------- The checkup ----------

export type Attention =
    /** The address isn't confirmed: Resend, Change. */
    | { kind: 'email'; email: string }
    /** A Studio role needs two-factor, and it is off: Set up. */
    | { kind: 'studio_two_factor' }
    /** A link that doesn't vouch for the address while two-factor is on: a reset by mail drops both. */
    | { kind: 'vouch'; provider: string; name: string }
    /** The one way in is a link: Add a password (where passwords sign in), Link another (where another is offered). */
    | { kind: 'one_way'; password: boolean; another: boolean }
    /** A link to a provider the site no longer offers: Remove. */
    | { kind: 'gone'; provider: string; name: string };

/** Whether the session holds a Studio permission: Studio's roles need two-factor (problem.two_factor_required). */
export const studioRole = (me: MeLike): boolean => me.permissions.some((p) => p.startsWith('studio.'));

/**
 * What puts the account at risk, worst first, each with what settles it. `links` and `ways` are null until they
 * have come: what needs them waits, the rest is said at once.
 */
export function checkup(me: MeLike, links: readonly Link[] | null, ways: Ways | null): Attention[] {
    const a = me.account;
    const out: Attention[] = [];
    if (!a.email_verified) out.push({ kind: 'email', email: a.email });
    if (studioRole(me) && !a.two_factor) out.push({ kind: 'studio_two_factor' });
    if (!links || !ways) return out;
    if (a.two_factor) for (const l of links) if (l.offered && !l.vouches) out.push({ kind: 'vouch', provider: l.provider, name: l.name });
    const password = a.has_password && ways.password;
    const offered = links.filter((l) => l.offered);
    if (!password && offered.length === 1) {
        const another = ways.providers.some((p) => !links.some((l) => l.provider === p.id));
        out.push({ kind: 'one_way', password: ways.password, another });
    }
    for (const l of links) if (!l.offered) out.push({ kind: 'gone', provider: l.provider, name: l.name });
    return out;
}

/** Which sections a checkup's item is about: their rows in the list carry a mark. */
export const attentionSection = (a: Attention): 'account' | 'security' => (a.kind === 'email' ? 'account' : 'security');

// ---------- Confirming it's you ----------

export type ConfirmOffer = {
    /** The password field (and the code, with two-factor). */
    password: boolean;
    /** The authenticator's code: with the password, before a provider (`start` takes it), and with a mailed code. */
    code: boolean;
    /** Linked providers the site offers: "Use {name} instead" under a password, "Continue with {name}" without one. */
    providers: { id: string; name: string }[];
    /** "Email me a link": an account without a password whose address is confirmed. */
    mail: boolean;
    /** None of these: "Confirm your email address first", with Resend when it isn't. */
    none: boolean;
};

/** What the confirm dialog offers this account, best first. `links` null until the list has come (then no providers yet). */
export function confirmOffer(account: AccountLike, links: readonly Link[] | null): ConfirmOffer {
    const providers = (links ?? []).filter((l) => l.offered).map((l) => ({ id: l.provider, name: l.name }));
    const password = account.has_password;
    const mail = !password && account.email_verified;
    return { password, code: account.two_factor, providers, mail, none: !password && !mail && providers.length === 0 };
}

/** What a confirmation's channels carry between tabs (`una.confirm`): the mailed link's page tells the waiting tab. */
export type ConfirmMessage = { type: 'confirmed'; until: string };
export function parseConfirmMessage(v: unknown): ConfirmMessage | null {
    if (!v || typeof v !== 'object') return null;
    const m = v as Record<string, unknown>;
    return m.type === 'confirmed' && typeof m.until === 'string' ? { type: 'confirmed', until: m.until } : null;
}

/**
 * Whole minutes left of a confirmation open until `until`, at least 1 while it is open (never more than are left,
 * whatever the two clocks say), 0 when it has ended or there is none.
 */
export function minutesLeft(until: string | null | undefined, now: number): number {
    const end = until ? Date.parse(until) : NaN;
    return Number.isFinite(end) && end > now ? Math.max(1, Math.min(10, Math.floor((end - now) / 60_000))) : 0;
}

// ---------- Ways to sign in ----------

export type ProviderRow =
    /** Linked and offered: the address it gave, when linked and used, Remove (or why not), the vouch warning. */
    | { kind: 'linked'; provider: string; name: string; email: string | null; linked: string; used: string; canRemove: boolean; vouches: boolean }
    /** Offered, not linked: Link; with two-factor on, the line saying which address keeps it safe. */
    | { kind: 'available'; provider: string; name: string; keepSafe: boolean }
    /** Linked to a provider the site no longer offers: never a way in, always removable. */
    | { kind: 'gone'; provider: string; name: string; email: string | null };

/** One row per provider the site offers, linked or not, in discovery's order; then links to those it no longer offers. */
export function providerRows(ways: Ways, links: readonly Link[], account: AccountLike): ProviderRow[] {
    const rows: ProviderRow[] = [];
    for (const p of ways.providers) {
        const l = links.find((x) => x.provider === p.id && x.offered);
        rows.push(
            l
                ? { kind: 'linked', provider: p.id, name: l.name || p.name, email: l.email, linked: l.created_at, used: l.last_used_at, canRemove: l.can_remove, vouches: l.vouches }
                : { kind: 'available', provider: p.id, name: p.name, keepSafe: account.two_factor },
        );
    }
    for (const l of links) {
        if (rows.some((r) => r.provider === l.provider)) continue;
        if (l.offered) rows.push({ kind: 'linked', provider: l.provider, name: l.name, email: l.email, linked: l.created_at, used: l.last_used_at, canRemove: l.can_remove, vouches: l.vouches });
        else rows.push({ kind: 'gone', provider: l.provider, name: l.name, email: l.email });
    }
    return rows;
}

/**
 * Why Remove isn't allowed, when it isn't: the last way in. What settles it: a password where passwords sign in
 * (`password`), another provider to link (`link`).
 */
export function lastWayOut(ways: Ways, links: readonly Link[], account: AccountLike): { password: boolean; link: boolean } {
    return { password: ways.password && !account.has_password, link: ways.providers.some((p) => !links.some((l) => l.provider === p.id && l.offered)) };
}

/** What the password row says and offers: none where passwords are off; Set where the account has none; Change. */
export const passwordRow = (ways: Ways, account: AccountLike): 'off' | 'set' | 'change' => (!ways.password ? 'off' : account.has_password ? 'change' : 'set');

// ---------- Sessions ----------

export type Device = { browser: string | null; os: string | null };

/** A session's browser and system, by its user agent, as NEO's sessions page reads them; null for what isn't known. */
export function deviceOf(userAgent: string | null | undefined): Device {
    const ua = userAgent ?? '';
    const os = /iPhone|iPad|iPod/.test(ua)
        ? 'iOS'
        : /Android/.test(ua)
          ? 'Android'
          : /CrOS/.test(ua)
            ? 'ChromeOS'
            : /Mac OS X|Macintosh/.test(ua)
              ? 'macOS'
              : /Windows/.test(ua)
                ? 'Windows'
                : /Linux/.test(ua)
                  ? 'Linux'
                  : null;
    const browser = /Edg(e|A|iOS)?\//.test(ua)
        ? 'Edge'
        : /OPR\/|Opera/.test(ua)
          ? 'Opera'
          : /SamsungBrowser\//.test(ua)
            ? 'Samsung Internet'
            : /Firefox\/|FxiOS\//.test(ua)
              ? 'Firefox'
              : /Chrome\/|CriOS\//.test(ua)
                ? 'Chrome'
                : /Version\/[\d.]+.*Safari\//.test(ua)
                  ? 'Safari'
                  : null;
    return { browser, os };
}

export type SessionLike = { id: string; current: boolean; last_seen_at: string; created_at: string };
/** This browser's first, then the most recently seen. */
export function sessionOrder<T extends SessionLike>(list: readonly T[]): T[] {
    return [...list].sort((a, b) => Number(b.current) - Number(a.current) || Date.parse(b.last_seen_at) - Date.parse(a.last_seen_at) || (a.id < b.id ? 1 : -1));
}

// ---------- Recovery codes ----------

/** The text file of new recovery codes: what they are for, where, and the codes one a line. */
export function recoveryFile(codes: readonly string[], words: { title: string; note: string }, site: string, email: string, at: Date): string {
    const day = at.toISOString().slice(0, 10);
    return [words.title, `${site} · ${email} · ${day}`, '', ...codes, '', words.note, ''].join('\n');
}

/** A secret in groups of four, for typing into an authenticator. */
export const grouped = (secret: string): string => (secret.replace(/\s+/g, '').match(/.{1,4}/g) ?? []).join(' ');

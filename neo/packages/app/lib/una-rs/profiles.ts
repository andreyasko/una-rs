/**
 * The account's profiles on una-rs, for NEO's profile switcher (the account
 * menu and "See all profiles"): the list from `GET /me`, shaped as UNA's
 * `account_profile_switcher` sends it, and switching with
 * `PUT /me/active-profile`, after which the viewer is read again.
 */
import { queryClient } from 'app/lib/platform/query-client';
import { getPath, imageUrl, paths, rs, type Schema } from './client';
import { toUser } from './page';

/** A profile as UNA's switcher lists it. */
export type SwitcherProfile = { id: string; display_name: string; url: string; avatar: string };

/** Profiles the account acts as: people and organizations, not the groups it made. */
export function actingProfiles(me: Schema<'Me'>): Schema<'Profile'>[] {
    return (me.profiles ?? []).filter((p) => p.kind !== 'group');
}

/** The account's profiles; `all` keeps the active one in, as UNA's `show_all`. */
export async function accountProfiles(all: boolean): Promise<{ active_profile_id?: string; profiles: SwitcherProfile[] }> {
    const me = await getPath<Schema<'Me'>>('/api/v1/me');
    const active = me.active_profile_id ?? undefined;
    const profiles = actingProfiles(me)
        .filter((p) => all || p.id !== active)
        .map((p) => ({ id: p.id, display_name: p.display_name, url: paths.profile(p.id), avatar: imageUrl(p.avatar, 'thumb') }));
    return { active_profile_id: active, profiles };
}

/**
 * Acts as profile `id` from now on in this session. Answers the viewer as NEO keeps
 * it, or null when una-rs refused (not one of the account's profiles).
 */
export async function switchProfile(id: string) {
    const { response } = await rs().PUT('/api/v1/me/active-profile', { body: { profile_id: id } });
    if (response.status !== 204) return null;
    const [me, unread] = await Promise.all([
        getPath<Schema<'Me'>>('/api/v1/me'),
        getPath<Schema<'UnreadCount'>>('/api/v1/notifications/unread-count').catch(() => null),
    ]);
    const user = toUser(me);
    if (!user || user.id !== id) return null;
    // What lists showed was the other profile's view of them.
    void queryClient.invalidateQueries({ queryKey: ['una-rs'] });
    return { ...user, notifications: unread?.unread ?? 0 };
}

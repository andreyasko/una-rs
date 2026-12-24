/**
 * Copying to the clipboard with a toast that says how it went. The browser may refuse, and a page on plain HTTP has no
 * clipboard at all: the toast then says so, never that it was copied.
 */
import { wrote } from './clipboard';
import { t } from './i18n';
import { notify } from './notify';

/** Copies `text`, and says `copied` or `failed`, both already worded. */
export async function copyText(text: string, copied: string, failed: string): Promise<void> {
    const done = await wrote(navigator.clipboard, text);
    notify(done ? { title: copied, kind: 'success' } : { title: failed, kind: 'error' });
}

/** Copies an address; one that couldn't be copied is in the toast, to copy by hand. */
export const copyLink = (url: string, copied: string = t('web.profile.link_copied')): Promise<void> => copyText(url, copied, t('web.profile.link_failed', { url }));

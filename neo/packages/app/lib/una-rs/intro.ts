/**
 * The words a landing opens with: una-rs's Intro block (`layout.intro`) and the
 * splash before Home carry a title and a slogan, with their translations by
 * locale. Kept apart from the components so both draw the same words.
 */

type Words = { title: string; slogan: string; action?: string | null };

/**
 * The words in the viewer's language (`pt-BR`, then `pt`), or the default
 * ones. A translation that leaves a part empty takes the default's.
 */
export function introWords(intro: { title: string; slogan: string; translations?: Record<string, Words> | null }, language: string): { title: string; slogan: string } {
    const found = translated(intro.translations, language);
    return { title: found?.title || intro.title, slogan: found?.slogan || intro.slogan };
}

/** The intro's button in the viewer's language, if it has one. */
export function introAction(
    intro: { action?: { label: string; href: string } | null; translations?: Record<string, Words> | null },
    language: string,
): { label: string; href: string } | null {
    if (!intro.action) return null;
    return { href: intro.action.href, label: translated(intro.translations, language)?.action || intro.action.label };
}

function translated(translations: Record<string, Words> | null | undefined, language: string): Words | undefined {
    return translations?.[language] ?? translations?.[language.split('-')[0] ?? ''];
}

/** The block kind of a landing's intro. */
export const INTRO_KIND = 'layout.intro';

/** Whether a page's cells hold an intro, which is the page's heading (so the page draws no cover). */
export function holdsIntro(cells: { blocks: { kind: string }[] }[]): boolean {
    return cells.some((cell) => cell.blocks.some((block) => block.kind === INTRO_KIND));
}

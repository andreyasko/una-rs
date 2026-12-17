/**
 * The words a landing opens with: una-rs's Intro block (`layout.intro`) and the
 * splash before Home carry a title and a slogan, with their translations by
 * locale. Kept apart from the components so both draw the same words.
 */

type Words = { title: string; slogan: string };

/**
 * The words in the viewer's language (`pt-BR`, then `pt`), or the default
 * ones. A translation that leaves a part empty takes the default's.
 */
export function introWords(intro: Words & { translations?: Record<string, Words> | null }, language: string): Words {
    const translations = intro.translations ?? {};
    const found = translations[language] ?? translations[language.split('-')[0] ?? ''];
    return { title: found?.title || intro.title, slogan: found?.slogan || intro.slogan };
}

/** The block kind of a landing's intro. */
export const INTRO_KIND = 'layout.intro';

/** Whether a page's cells hold an intro, which is the page's heading (so the page draws no cover). */
export function holdsIntro(cells: { blocks: { kind: string }[] }[]): boolean {
    return cells.some((cell) => cell.blocks.some((block) => block.kind === INTRO_KIND));
}

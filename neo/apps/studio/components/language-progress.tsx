import { percent } from '@/lib/key-rows';

/** How much of the site's messages a language words itself: the count, the share and a bar. */
export function LanguageProgress({ title, translated, total, className = '' }: { title: string; translated: number; total: number; className?: string }) {
    const share = percent(translated, total);
    const left = Math.max(0, total - translated);
    return (
        <div className={className}>
            <div className="flex items-baseline justify-between gap-3 text-xs text-muted tabular-nums">
                <span>
                    {translated.toLocaleString()} of {total.toLocaleString()} messages
                </span>
                <span>{left === 0 ? 'All worded' : `${share}%`}</span>
            </div>
            <div
                role="progressbar"
                aria-label={`${title}: messages worded`}
                aria-valuemin={0}
                aria-valuemax={total}
                aria-valuenow={Math.min(translated, total)}
                aria-valuetext={`${translated.toLocaleString()} of ${total.toLocaleString()}`}
                className="mt-1 h-1.5 overflow-hidden rounded-full bg-black/10 dark:bg-white/15"
            >
                <div className="h-full rounded-full bg-green-600 transition-[width] duration-300 dark:bg-green-500" style={{ width: `${share}%` }} />
            </div>
        </div>
    );
}

/**
 * A language's own name inside Studio's English: marked as that language, and
 * kept apart from the sentence around it, so a name written right to left
 * doesn't reorder its neighbours.
 */
export function LanguageName({ language }: { language: { locale: string; title: string } }) {
    return <bdi lang={language.locale}>{language.title}</bdi>;
}

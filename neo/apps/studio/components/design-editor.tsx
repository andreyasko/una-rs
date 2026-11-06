'use client';

/**
 * A block's design per screen, as UNA's Pages builder sets it: the parts of
 * its frame (title, background, padding), and the screens the block and each
 * part are hidden on. Phone, tablet and desktop are the web's widths; App is
 * the mobile app on any screen.
 */
import type { Schema } from '@/lib/api';

type Design = Schema<'BlockDesign'>;
type Screen = Schema<'Screen'>;
type Part = 'hidden_on' | 'title_hidden_on' | 'bg_hidden_on' | 'padding_hidden_on';

const SCREENS: { value: Screen; label: string }[] = [
    { value: 'phone', label: 'Phone' },
    { value: 'tablet', label: 'Tablet' },
    { value: 'desktop', label: 'Desktop' },
    { value: 'mobile-app', label: 'App' },
];

const ROWS: { part: Part; label: string; frame?: 'title' | 'bg' | 'padding' }[] = [
    { part: 'hidden_on', label: 'Block' },
    { part: 'title_hidden_on', label: 'Title', frame: 'title' },
    { part: 'bg_hidden_on', label: 'Background', frame: 'bg' },
    { part: 'padding_hidden_on', label: 'Padding', frame: 'padding' },
];

/** The design as saved: empty lists and an automatic frame left out. */
function tidy(design: Design): Design | undefined {
    const out: Design = {};
    if (design.frame) out.frame = design.frame;
    for (const { part } of ROWS) if (design[part]?.length) out[part] = design[part];
    return Object.keys(out).length ? out : undefined;
}

export function DesignEditor({ design, onChange }: { design: Design | undefined; onChange: (design: Design | undefined) => void }) {
    const value = design ?? {};
    const frame = value.frame;
    const set = (next: Design) => onChange(tidy(next));
    return (
        <fieldset className="space-y-3 text-sm">
            <legend className="mb-1 text-sm text-gray-700 dark:text-gray-300">Design</legend>
            <div className="flex flex-wrap items-center gap-x-4 gap-y-2">
                <label className="flex items-center gap-2">
                    <input
                        type="checkbox"
                        checked={!frame}
                        onChange={(e) => set({ ...value, frame: e.target.checked ? null : { title: true, bg: true, padding: true } })}
                    />
                    Automatic frame
                </label>
                {frame &&
                    (['title', 'bg', 'padding'] as const).map((part) => (
                        <label key={part} className="flex items-center gap-2">
                            <input type="checkbox" checked={frame[part]} onChange={(e) => set({ ...value, frame: { ...frame, [part]: e.target.checked } })} />
                            {part === 'bg' ? 'Background' : part === 'title' ? 'Title' : 'Padding'}
                        </label>
                    ))}
            </div>
            <p className="text-xs text-gray-500 dark:text-gray-400">
                {frame ? 'The parts of the block’s frame.' : 'Lists draw their own cards; other blocks get a card, titled when they have a title.'}
            </p>
            <table className="text-sm">
                <caption className="mb-1 text-left text-xs text-gray-500 dark:text-gray-400">Hide on</caption>
                <thead>
                    <tr>
                        <td />
                        {SCREENS.map((s) => (
                            <th key={s.value} scope="col" className="px-2 text-xs font-medium text-gray-600 dark:text-gray-400">
                                {s.label}
                            </th>
                        ))}
                    </tr>
                </thead>
                <tbody>
                    {ROWS.map((row) => {
                        // A part the frame doesn't have has nothing to hide.
                        const absent = !!row.frame && !!frame && !frame[row.frame];
                        const hidden = value[row.part] ?? [];
                        return (
                            <tr key={row.part}>
                                <th scope="row" className="pr-3 text-left font-normal text-gray-700 dark:text-gray-300">
                                    {row.label}
                                </th>
                                {SCREENS.map((s) => (
                                    <td key={s.value} className="px-2 text-center">
                                        <input
                                            type="checkbox"
                                            aria-label={`Hide ${row.label.toLowerCase()} on ${s.label.toLowerCase()}`}
                                            disabled={absent}
                                            checked={hidden.includes(s.value)}
                                            onChange={(e) =>
                                                set({
                                                    ...value,
                                                    [row.part]: e.target.checked ? [...hidden, s.value] : hidden.filter((x) => x !== s.value),
                                                })
                                            }
                                        />
                                    </td>
                                ))}
                            </tr>
                        );
                    })}
                </tbody>
            </table>
        </fieldset>
    );
}

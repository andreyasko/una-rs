import { For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { ChangeChip, ReferenceTable } from '../reference-table';
import { SEGMENTS, type Change, type Segment } from '../reference';
import { Specimen, type SpecimenMeta } from '../specimen';

const BASELINE =
    'UNA master @ b97ba435c9 and its field edge from unacms/UNA#6689; NEO in the same checkout; una-rs as it was on the morning of 2026-12-01. Measured in the sources and on the live pages (UNA yasko.local:8088, NEO localhost:3000).';

function SegmentSpecimen(props: { segment: Segment }): JSX.Element {
    return (
        <Specimen
            id={`reference-${props.segment.id}`}
            title={`Across UNA · NEO · una-rs: ${props.segment.title.toLowerCase()}`}
            description={props.segment.summary}
            source="showcase/reference.ts"
            tags={['reference', 'UNA', 'NEO']}
            foot={<span>{BASELINE}</span>}
        >
            <ReferenceTable segment={props.segment} />
        </Specimen>
    );
}

const count = (s: Segment, c: Change) => s.rows.filter((r) => r.change === c).length;

/** Every segment in one table: how many of its items already match, and who changes for the rest. */
function Summary(): JSX.Element {
    const open = () => SEGMENTS.flatMap((s) => s.rows.filter((r) => r.change === 'open').map((r) => ({ segment: s.title, ...r })));
    return (
        <Specimen
            id="reference-summary"
            title="Common defaults across UNA, NEO and una-rs"
            description="Where UNA and NEO agree, una-rs takes it. Where they differ, the default is one of the two, named. Where all three differ, or a written una-rs rule says otherwise, the owner decides. Each section has its segment’s full table."
            source="showcase/reference.ts"
            tags={['reference', 'parity', 'defaults', 'UNA', 'NEO']}
            foot={<span>{BASELINE}</span>}
        >
            <div class="ui-ref-scroll">
                <table class="ui-matrix ui-ref-summary">
                    <caption class="visually-hidden">Segments, and how many items each project changes</caption>
                    <thead>
                        <tr>
                            <th scope="col">Segment</th>
                            <th scope="col">Items</th>
                            <th scope="col">Already shared</th>
                            <th scope="col">UNA changes</th>
                            <th scope="col">NEO changes</th>
                            <th scope="col">Both change</th>
                            <th scope="col">Owner decides</th>
                        </tr>
                    </thead>
                    <tbody>
                        <For each={SEGMENTS}>
                            {(s) => (
                                <tr>
                                    <th scope="row"><a href={`/ui/${s.section}#specimen-reference-${s.id}`}>{s.title}</a></th>
                                    <td>{s.rows.length}</td>
                                    <td>{count(s, 'none')}</td>
                                    <td>{count(s, 'una')}</td>
                                    <td>{count(s, 'neo')}</td>
                                    <td>{count(s, 'both')}</td>
                                    <td>{count(s, 'open')}</td>
                                </tr>
                            )}
                        </For>
                    </tbody>
                </table>
            </div>
            <h3 class="ui-ref-heading">The owner’s to decide</h3>
            <Show when={open().length} fallback={<p class="ui-specimen-desc">Nothing is open: the owner decided the last rows on 2026-12-02 (each says so in its note).</p>}>
                <ul class="ui-ref-open">
                    <For each={open()}>
                        {(r) => (
                            <li>
                                <ChangeChip change="open" /> <strong>{r.segment}: {r.item}.</strong> UNA {r.una}; NEO {r.neo}; una-rs {r.before}. {r.note ?? ''}
                            </li>
                        )}
                    </For>
                </ul>
            </Show>
        </Specimen>
    );
}

export const REFERENCE_SPECIMENS: SpecimenMeta[] = [
    {
        id: 'reference-summary',
        section: 'reference',
        title: 'Common defaults across UNA, NEO and una-rs',
        description: 'Each design segment: what is shared, who changes, and what the owner decides.',
        source: 'showcase/reference.ts',
        tags: ['reference', 'parity', 'defaults', 'UNA', 'NEO', 'decision'],
        render: () => <Summary />,
    },
    ...SEGMENTS.map(
        (segment): SpecimenMeta => ({
            id: `reference-${segment.id}`,
            section: segment.section,
            title: `Across UNA · NEO · una-rs: ${segment.title}`,
            description: segment.summary,
            source: 'showcase/reference.ts',
            tags: ['reference', 'parity', 'UNA', 'NEO', segment.id, ...segment.rows.map((r) => r.item)],
            render: () => <SegmentSpecimen segment={segment} />,
        }),
    ),
];

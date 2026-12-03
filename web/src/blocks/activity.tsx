/** The `activity` block, the twin of crates/una-web/templates/blocks/activity.html: one activity, as a feed shows it. */
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../app/api';
import { ActivityCard, Frame, type BlockProps } from './parts';

export function Activity(props: BlockProps): JSX.Element {
    const d = () => props.block.data as Schemas['Activity'];
    return (
        <Frame block={props.block} renderer="activity">
            <ActivityCard a={d()} top={props.block.heading} />
        </Frame>
    );
}

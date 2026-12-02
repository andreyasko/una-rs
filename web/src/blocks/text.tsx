/** The `text` block, the twin of crates/una-web/templates/blocks/text.html: rich text, in the viewer's language when the block has it (the server renders the default). */
import type { JSX } from '@solidjs/web';
import { catalog } from '../app/i18n';
import { Frame, type BlockProps } from './parts';

export function Text(props: BlockProps): JSX.Element {
    const d = () => props.block.data as { body_html: string; translations?: Record<string, string> };
    // The viewer's language when the block has it; the server renders the default.
    const body = () => d().translations?.[catalog()?.locale ?? ''] ?? d().body_html;
    return (
        <Frame block={props.block} renderer="text">
            <div class="prose" innerHTML={body()} />
        </Frame>
    );
}

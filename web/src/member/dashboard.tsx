/**
 * The `identity.dashboard` block: a tile for each count the member's modules
 * keep (friends, followers, posts, groups ...), each leading to its page, as
 * UNA's account dashboard (`GET /me/dashboard`). Members only, so it has no
 * twin among the blocks una-rs renders for guests.
 */
import { For } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../app/api';
import { catalog, t } from '../app/i18n';
import { Icon } from '../frame/icon';
import { Frame, type Block } from '../blocks/parts';

export function Dashboard(props: { block: Block }): JSX.Element {
    const tiles = () => (Array.isArray(props.block.data) ? (props.block.data as Schemas['DashboardTile'][]) : []);
    const n = (x: number) => new Intl.NumberFormat(catalog()?.locale ?? 'en').format(x);
    return (
        <Frame block={props.block} renderer="dashboard" surface="canvas">
            <ul class="dashboard-tiles" data-ui="dashboard-tiles">
                <For each={tiles()}>
                    {(tile) => (
                        <li>
                            <a class="card dashboard-tile" href={tile.path} data-key={tile.key}>
                                <Icon name={tile.icon} />
                                <strong class="dashboard-count">{n(tile.count)}</strong>
                                <span class="muted">{t(tile.title_key)}</span>
                            </a>
                        </li>
                    )}
                </For>
            </ul>
        </Frame>
    );
}

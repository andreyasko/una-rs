/**
 * Payments' own pages for a member (docs/payments.md, "The pages"): the
 * roles on sale, and one order. A lazy chunk of the member's page; a guest
 * is sent to sign in by una-rs before the app loads.
 */
import { Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Me } from '../app/api';
import { OrderPage } from './order';
import { RolesPage } from './roles';
import type { Screen } from './routes';
import './payments.css';

export function PaymentsScreen(props: { screen: Screen; me: Me }): JSX.Element {
    const order = () => (props.screen.kind === 'order' ? props.screen : null);
    return (
        // What a buyer holds is the acting profile's: another profile's page is drawn anew.
        <Show when={props.me.active_profile_id ?? 'none'} keyed>
            {(_profile) => (
                <Show when={order()} fallback={<RolesPage me={props.me} />}>
                    <Show when={order()?.id} keyed>
                        {(id) => <OrderPage id={id} cancelled={order()?.cancelled ?? false} me={props.me} />}
                    </Show>
                </Show>
            )}
        </Show>
    );
}

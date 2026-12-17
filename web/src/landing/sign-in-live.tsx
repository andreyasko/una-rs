/**
 * What the sign-in form block (blocks/form.tsx) does once someone uses it: sign in,
 * the authenticator code step, and the way to the member's home. Apart from
 * the block, so drawing a landing loads none of it.
 */
import type { JSX } from '@solidjs/web';
import { signIn as send, verifyTwoFactor } from '../app/auth';
import { problemText } from '../app/problems';
import { navigate } from '../app/router';
import { CodeForm } from '../pages/sign-in-parts';

export const signIn = send;

/** The words for what went wrong, as the sign-in page shows them. */
export const problem = (err: unknown): string => problemText(err);

/** `/`, which is the member's home once they're signed in. */
export const home = (): void => navigate('/', { replace: true });

export function TwoFactor(props: { challenge: string }): JSX.Element {
    return <CodeForm challenge={props.challenge} verify={verifyTwoFactor} done={home} />;
}

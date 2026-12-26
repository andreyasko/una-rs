// Sign-in through a provider, the decisions (src/app/external.ts): Node runs
// the TypeScript file as it is (type stripping); it imports nothing.
//
// - `?next=` leads only to a path on this site, kept or typed.
// - The provider's page is an http(s) address or nothing.
// - What the tab kept is read back whole or not at all.
// - The page a provider sends the browser back to posts a callback only for
//   the sign-in this tab started, shows a kept step again after a reload,
//   and says a refusal or an address that isn't its own without asking.
// - After a refusal, only a request nothing read is sent again as it was.
// - The sign-up form's body: the email only when the provider gave none,
//   the site's fields as entries tagged with their types.
//
//   node scripts/test-external.mjs

const x = await import('../src/app/external.ts');

let failed = 0;
function expect(name, ok, observed) {
    if (!ok) failed += 1;
    console.log(`${ok ? 'PASS' : 'FAIL'}  ${name}${ok ? '' : `: ${JSON.stringify(observed)}`}`);
}
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);

// ---------- ?next= ----------
{
    const out = ['/studio', '/a?b=1#c', '//evil.example', '/\\evil.example', 'https://evil.example/', 'javascript:alert(1)', '', undefined, 7].map(x.safeNext);
    expect('next is a path on this site, or the home page', same(out, ['/studio', '/a?b=1#c', '/', '/', '/', '/', '/', '/', '/']), out);
    // Browsers drop tabs and line breaks from an address, and read a backslash as a slash: these name another host.
    const sly = ['/\t/evil.example', '/\n/evil.example/x', '/\t\\evil.example', '\\/evil.example', '/%2F/evil.example', '/ok/../x'].map(x.safeNext);
    expect('as a browser would read it: a tab or a line break hides no second slash', same(sly, ['/', '/', '/', '/', '/%2F/evil.example', '/x']), sly);
    const back = [x.signInPath('/'),x.signInPath('/studio/pages?x=1'), x.signInPath('//evil.example')];
    expect('the sign-in page is linked with where to go afterwards', same(back, ['/sign-in', '/sign-in?next=%2Fstudio%2Fpages%3Fx%3D1', '/sign-in']), back);
}

// ---------- The provider's page ----------
{
    const out = ['https://idp.example/authorize?state=s1', 'http://127.0.0.1:9/a?state=s', 'javascript:alert(1)', '/authorize', 'data:text/html,x', null].map(x.providerPage);
    expect('the provider page is http(s) or nothing', same(out, ['https://idp.example/authorize?state=s1', 'http://127.0.0.1:9/a?state=s', null, null, null, null]), out);
    const states = [x.stateOf('https://idp.example/authorize?client_id=c&state=abc'), x.stateOf('https://idp.example/authorize'), x.stateOf('nope')];
    expect('its state is read from the address', same(states, ['abc', null, null]), states);
}

// ---------- What the tab kept ----------
const kept = { provider: 'google', name: 'Google', flow: 'f1', state: 's1', next: '/studio' };
{
    expect('a record is read back', same(x.parsePending(JSON.stringify(kept)), { ...kept, step: undefined }), x.parsePending(JSON.stringify(kept)));
    const bad = [null, '', 'not json', '[]', '{}', JSON.stringify({ ...kept, flow: '' }), JSON.stringify({ ...kept, state: 5 })].map(x.parsePending);
    expect('anything less than a whole record is none', bad.every((b) => b === null), bad);
    const evil = x.parsePending(JSON.stringify({ ...kept, next: '//evil.example', name: null }));
    expect('a kept next is held to this site too, and a missing name is the id', evil.next === '/' && evil.name === 'google', evil);
    const code = x.parsePending(JSON.stringify({ ...kept, step: { kind: 'code', challenge: 'c1' } }));
    const signup = x.parsePending(JSON.stringify({ ...kept, step: { kind: 'signup', token: 't1', expires_at: '2026-11-22T10:00:00Z', suggested: { display_name: 'Ana', email: 7 }, email_required: true } }));
    const junk = x.parsePending(JSON.stringify({ ...kept, step: { kind: 'signup' } }));
    expect(
        'a step is kept whole, or dropped',
        same(code.step, { kind: 'code', challenge: 'c1' }) && same(signup.step.suggested, { display_name: 'Ana', email: null }) && signup.step.email_required && junk.step === undefined,
        [code, signup, junk],
    );
}

// ---------- The page a provider sends the browser back to ----------
{
    const provider = ['/auth/callback/google', '/auth/callback/google/', '/auth/callback/my%5Fidp', '/auth/callback/', '/auth/callback/a/b', '/auth/callback/%E0'].map(x.callbackProvider);
    expect('the provider is the last part of the address', same(provider, ['google', 'google', 'my_idp', '', '', '']), provider);

    const a = (search, pending = kept, id = 'google') => x.arrival(id, search, pending);
    expect('code and state of this tab are posted with its secret', same(a('?code=c1&state=s1'), { do: 'callback', code: 'c1', state: 's1', flow: 'f1' }), a('?code=c1&state=s1'));
    expect("another sign-in's state posts nothing", a('?code=c1&state=other').do === 'lost', a('?code=c1&state=other'));
    expect("another provider's address posts nothing", a('?code=c1&state=s1', kept, 'microsoft').do === 'lost', a('?code=c1&state=s1', kept, 'microsoft'));
    expect('a tab that kept nothing posts nothing', a('?code=c1&state=s1', null).do === 'lost', a('?code=c1&state=s1', null));
    expect('an address without a code posts nothing', a('').do === 'lost' && a('?state=s1').do === 'lost', [a(''), a('?state=s1')]);
    expect("the provider's refusal is said without asking", a('?error=access_denied&state=s1').do === 'denied' && a('?error=server_error', null).do === 'denied', [a('?error=access_denied&state=s1'), a('?error=server_error', null)]);
    expect('a refusal beside a code of another sign-in is not trusted', a('?error=x&code=c&state=other').do === 'lost', a('?error=x&code=c&state=other'));

    const step = { kind: 'signup', token: 't1', expires_at: 'x', suggested: { display_name: null, email: null }, email_required: true };
    const stepped = { ...kept, step };
    expect('a kept step is shown again after a reload', same(a('', stepped), { do: 'step', step }), a('', stepped));
    expect('and before the address lost its code: the code is not posted twice', a('?code=c1&state=s1', stepped).do === 'step', a('?code=c1&state=s1', stepped));
    expect("a step isn't shown for another sign-in's address", a('?code=c2&state=other', stepped).do === 'lost', a('?code=c2&state=other', stepped));
}

// ---------- After a refusal ----------
{
    const r = (status, code) => x.remedy(status, code);
    const resend = [r(0, 'network'), r(429, 'rate_limited'), r(503, 'overloaded')];
    expect('a request nothing read is sent again as it was', resend.every((v) => v === 'resend'), resend);
    const restart = [r(401, 'external_state_invalid'), r(401, 'external_token_invalid'), r(503, 'provider_unavailable'), r(409, 'contended'), r(500, 'internal'), r(401, 'signup_token_invalid')];
    expect('a spent state starts a new sign-in, the provider out of reach too', restart.every((v) => v === 'restart'), restart);
    expect('an email someone has says how to get into that account', r(409, 'external_link_required') === 'link', r(409, 'external_link_required'));
    const stop = ['provider_disabled', 'provider_unknown', 'external_signup_off', 'registration_closed', 'account_suspended', 'invite_required'].map((c) => r(403, c));
    expect('what would end the same way offers no new sign-in', stop.every((v) => v === 'stop'), stop);
}

// ---------- The sign-up form ----------
{
    const hints = [
        { field: 'display_name', widget: 'text' },
        { field: 'handle', widget: 'text' },
        { field: 'email', widget: 'email' },
        { field: 'token', widget: 'hidden' },
        { field: 'city', widget: 'text', label_key: 'form.fields.city', entry: { list: 'fields', name: 'city', value_type: 'text' } },
        { field: 'age', widget: 'number', entry: { list: 'fields', name: 'age', value_type: 'number' } },
        { field: 'born', widget: 'date', entry: { list: 'fields', name: 'born', value_type: 'date' } },
        { field: 'seen', widget: 'date_time', entry: { list: 'fields', name: 'seen', value_type: 'datetime' } },
        { field: 'news', widget: 'toggle', entry: { list: 'fields', name: 'news', value_type: 'boolean' } },
        { field: 'langs', widget: 'checkboxes', entry: { list: 'fields', name: 'langs', value_type: 'checkboxes' } },
        { field: 'pay', widget: 'range', entry: { list: 'fields', name: 'pay', value_type: 'range' } },
        { field: 'bio', widget: 'rich_text', entry: { list: 'fields', name: 'bio', value_type: 'rich_text' } },
        { field: 'pet', widget: 'select', entry: { list: 'fields', name: 'pet', value_type: 'select' } },
        { field: 'org', widget: 'text', entry: { list: 'fields', name: 'org', value_type: 'text' }, when: { field: 'kind', equals: 'organization' } },
    ];
    const form = new FormData();
    for (const [k, v] of [
        ['display_name', '  Ana Lee '],
        ['handle', ''],
        ['email', 'ana@example.test'],
        ['city', 'Lisbon'],
        ['age', '41'],
        ['born', '1985-02-03'],
        ['seen', '2026-11-22T10:00'],
        ['news', 'true'],
        ['langs', 'pt'],
        ['langs', 'en'],
        ['pay.min', '1'],
        ['pay.max', '2.5'],
        ['bio', 'a <b> & c\nd\n\ne'],
        ['pet', ''],
        ['org', 'hidden by its condition'],
    ])
        form.append(k, v);

    const withEmail = x.signupBody('t1', hints, form, true);
    expect('the name is trimmed, an empty handle left out, the email sent when asked for', withEmail.token === 't1' && withEmail.display_name === 'Ana Lee' && !('handle' in withEmail) && withEmail.email === 'ana@example.test', withEmail);
    const without = x.signupBody('t1', hints, form, false);
    expect("the email isn't sent when the provider gave one", !('email' in without), without);
    const by = Object.fromEntries(withEmail.fields.map((f) => [f.field, f.value]));
    expect(
        "the site's fields are entries tagged with their types",
        same(by.city, { type: 'text', value: 'Lisbon' }) &&
            same(by.age, { type: 'number', value: 41 }) &&
            same(by.born, { type: 'date', value: '1985-02-03' }) &&
            by.seen.type === 'datetime' &&
            by.seen.value === new Date('2026-11-22T10:00').toISOString() &&
            same(by.news, { type: 'boolean', value: true }) &&
            same(by.langs, { type: 'checkboxes', values: ['pt', 'en'] }) &&
            same(by.pay, { type: 'range', min: 1, max: 2.5 }),
        by,
    );
    expect('rich text typed here is sent as its paragraphs and lines, escaped, never as markup', same(by.bio, { type: 'rich_text', value_html: '<p>a &lt;b&gt; &amp; c<br>d</p><p>e</p>' }), by.bio);
    expect('a field left empty, or hidden by its condition, is not sent', !('pet' in by) && !('org' in by), Object.keys(by));

    const signing = new FormData();
    for (const [k, v] of [
        ['display_name', ' Ana Lee'],
        ['handle', ' ana '],
        ['email', ' ana@example.test '],
        ['password', ' two words '],
        ['city', 'Lisbon'],
        ['pet', ''],
    ])
        signing.append(k, v);
    const reg = x.registerBody(hints, signing, 'code-1');
    expect(
        'a sign-up sends the email and handle trimmed, the password as typed, a session for this browser and the invitation',
        reg.email === 'ana@example.test' && reg.handle === 'ana' && reg.password === ' two words ' && reg.display_name === 'Ana Lee' && reg.client === 'web' && reg.invite === 'code-1',
        reg,
    );
    const regBy = Object.fromEntries(reg.fields.map((f) => [f.field, f.value]));
    expect("a sign-up's site fields are sent as the provider's sign-up sends them", same(regBy.city, { type: 'text', value: 'Lisbon' }) && !('pet' in regBy), regBy);
    const bare = new FormData();
    bare.append('email', 'b@example.test');
    bare.append('display_name', 'B');
    const plain = x.registerBody(hints, bare);
    expect('without an invitation or a handle neither is sent, nor an empty list of fields', !('invite' in plain) && !('handle' in plain) && !('fields' in plain) && plain.password === '', plain);

    const keys = [x.labelKeys('identity.external_signup', hints[0]), x.labelKeys('identity.external_signup', hints[4])];
    expect("a label is the form's own words first, then its module's; a site field's own key", same(keys, [['form.identity.external_signup.display_name', 'form.identity.display_name', 'form.display_name'], ['form.fields.city']]), keys);
    expect("a field's problems are under its entry's list", x.errorField(hints[4]) === 'fields.city' && x.errorField(hints[0]) === 'display_name', [x.errorField(hints[4]), x.errorField(hints[0])]);

    const parts = x.noticeParts(`By signing up, you agree to the ${x.MARK}terms${x.MARK} and ${x.MARK}privacy${x.MARK}.`);
    expect('a notice is its words and its links in order', same(parts, [{ text: 'By signing up, you agree to the ' }, { link: 'terms' }, { text: ' and ' }, { link: 'privacy' }, { text: '.' }]), parts);
}

// ---------- A confirmation or a link (stage 4k, docs/web-member-settings.md) ----------
{
    const base = { provider: 'g', name: 'Google', flow: 'F', state: 'S', next: '/settings/security' };
    const link = x.parsePending(JSON.stringify({ ...base, purpose: 'link' }));
    const confirm = x.parsePending(JSON.stringify({ ...base, purpose: 'confirm', window: true }));
    const odd = x.parsePending(JSON.stringify({ ...base, purpose: 'steal', window: true }));
    const linkWindow = x.parsePending(JSON.stringify({ ...base, purpose: 'link', window: true }));
    expect('a link and a confirmation are kept with their purpose; a sign-in has none', link.purpose === 'link' && confirm.purpose === 'confirm' && odd.purpose === undefined, [link, confirm, odd]);
    expect('only a confirmation goes through a window of its own', confirm.window === true && odd.window === undefined && linkWindow.window === undefined, [confirm.window, odd.window, linkWindow.window]);
    expect("a link's next is held to a path on this site", x.parsePending(JSON.stringify({ ...base, purpose: 'link', next: '//evil.example' })).next === '/', null);

    // The window asks the tab that opened it for the state it was sent back with.
    expect('the callback page asks about a state this tab did not start', x.unknownState('g', '?code=c&state=S', null) === 'S' && x.unknownState('g', '?code=c&state=S', { ...base, state: 'T' }) === 'S' && x.unknownState('g', '?error=access_denied&state=S', null) === 'S', null);
    expect("and not about its own, nor without a state", x.unknownState('g', '?code=c&state=S', base) === null && x.unknownState('g', '?code=c', null) === null && x.unknownState('h', '?state=S', { ...base, provider: 'h' }) === null, null);
    const answered = x.parseChannel({ type: 'flow', state: 'S', pending: { ...base, purpose: 'confirm' } });
    expect('the opener answers with the flow, which the window takes as a window of its own', answered?.type === 'flow' && answered.pending.flow === 'F' && answered.pending.window === true, answered);
    const refused = [
        x.parseChannel({ type: 'flow', state: 'S', pending: { ...base, state: 'OTHER', purpose: 'confirm' } }),
        x.parseChannel({ type: 'flow', state: 'S', pending: { ...base } }),
        x.parseChannel({ type: 'flow', state: 'S', pending: { ...base, purpose: 'link' } }),
        x.parseChannel({ type: 'done', state: 'S' }),
        x.parseChannel({ type: 'ask' }),
        x.parseChannel('ask'),
        x.parseChannel(null),
    ];
    expect("a flow for another state, a sign-in's or a link's, and anything not whole are not taken", refused.every((m) => m === null), refused);
    const said = [x.parseChannel({ type: 'ask', state: 'S' }), x.parseChannel({ type: 'done', state: 'S', until: '2026-11-24T10:00:00Z' }), x.parseChannel({ type: 'failed', state: 'S', code: 'external_identity_mismatch' })];
    expect('the window asks, and says how it ended', same(said, [{ type: 'ask', state: 'S' }, { type: 'done', state: 'S', until: '2026-11-24T10:00:00Z' }, { type: 'failed', state: 'S', code: 'external_identity_mismatch' }]), said);
    // Once the flow is answered, the window's callback is posted as a sign-in's would be.
    const back = x.arrival('g', '?code=c&state=S', answered.pending);
    expect("then the window posts the callback with the opener's secret", same(back, { do: 'callback', code: 'c', state: 'S', flow: 'F' }), back);
}

console.log(failed ? `${failed} failed` : 'all passed');
process.exit(failed ? 1 : 0);

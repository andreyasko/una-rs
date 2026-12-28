import test from 'node:test';
import assert from 'node:assert/strict';
import { AFTER_MS, WITHIN_MS, saysWhatMayBeDone, watchSettings } from './settings-watch.ts';

test('changes in a row are asked about once, at a moment of this app’s own', (t) => {
    t.mock.timers.enable({ apis: ['setTimeout'] });
    let asked = 0;
    const heard = watchSettings({ ask: () => void asked++, random: () => 0.5 });
    heard({ type: 'config.changed' });
    heard({ type: 'config.changed' });
    t.mock.timers.tick(AFTER_MS + WITHIN_MS / 2 - 1);
    assert.equal(asked, 0);
    t.mock.timers.tick(1);
    assert.equal(asked, 1);
    t.mock.timers.tick(10 * WITHIN_MS);
    assert.equal(asked, 1);

    heard({ type: 'config.changed' });
    t.mock.timers.tick(WITHIN_MS);
    assert.equal(asked, 2);
});

test('a stream that starts again asks, the first one does not', (t) => {
    t.mock.timers.enable({ apis: ['setTimeout'] });
    let asked = 0;
    const heard = watchSettings({ ask: () => void asked++, random: () => 0 });
    heard({ type: 'open' });
    heard({ type: 'sync', protocol: 1 });
    heard({ type: 'sync' });
    t.mock.timers.tick(WITHIN_MS);
    assert.equal(asked, 0);

    heard({ type: 'close' });
    heard({ type: 'open' });
    t.mock.timers.tick(WITHIN_MS);
    assert.equal(asked, 0);
    heard({ type: 'sync', protocol: 1 });
    t.mock.timers.tick(AFTER_MS);
    assert.equal(asked, 1);

    // A page without the stream was shown meanwhile: nobody listened when the socket closed.
    heard({ type: 'open' });
    heard({ type: 'sync', protocol: 1 });
    t.mock.timers.tick(AFTER_MS);
    assert.equal(asked, 2);
});

test('a socket opened only to be closed asks nothing, however often', (t) => {
    t.mock.timers.enable({ apis: ['setTimeout'] });
    let asked = 0;
    const heard = watchSettings({ ask: () => void asked++, random: () => 0 });
    for (let i = 0; i < 3; i++) {
        heard({ type: 'open' });
        heard({ type: 'close' });
        t.mock.timers.tick(32_000);
    }
    assert.equal(asked, 0);
});

test('what the stream keeps, and what a form was filled in from, are left alone', () => {
    const list = (endpoint: string) => saysWhatMayBeDone(['una-rs', 'list', endpoint]);
    assert.equal(list('/api/v1/posts?limit=20'), true);
    assert.equal(list('/api/v1/content/7/comments'), true);
    assert.equal(list('/api/v1/feeds/home'), false);
    assert.equal(list('/api/v1/notifications?limit=20'), false);
    assert.equal(saysWhatMayBeDone(['una-rs', 'menu-items', 'add']), true);
    assert.equal(saysWhatMayBeDone(['una-rs', 'choices', '/me/groups']), true);
    assert.equal(saysWhatMayBeDone(['una-rs', 'form-item', '/api/v1/posts/7']), false);
    assert.equal(saysWhatMayBeDone(['una', '/api.php?r=q', 'en']), false);
});

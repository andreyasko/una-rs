import test from 'node:test';
import assert from 'node:assert/strict';
import { holdsIntro, introAction, introWords } from './intro.ts';

const intro = {
    title: 'Connect. Share. Create.',
    slogan: 'Acme is an online community.',
    translations: {
        ru: { title: 'Общайтесь. Делитесь. Создавайте.', slogan: 'Acme — онлайн-сообщество.' },
        pt: { title: 'Conecte. Compartilhe. Crie.', slogan: '' },
    },
};

test("the viewer's language gives the intro's words", () => {
    assert.deepEqual(introWords(intro, 'ru'), intro.translations.ru);
});

test('a regional language falls back to its base language', () => {
    assert.equal(introWords(intro, 'ru-RU').title, intro.translations.ru.title);
});

test('a language with no translation gets the default words', () => {
    assert.deepEqual(introWords(intro, 'de'), { title: intro.title, slogan: intro.slogan });
    assert.deepEqual(introWords({ title: 'T', slogan: 'S' }, ''), { title: 'T', slogan: 'S' });
});

test("a translation's empty part takes the default's", () => {
    assert.deepEqual(introWords(intro, 'pt-BR'), { title: intro.translations.pt.title, slogan: intro.slogan });
});

test('a page with an intro is a landing, which draws no cover', () => {
    assert.equal(holdsIntro([{ blocks: [{ kind: 'layout.intro' }] }, { blocks: [{ kind: 'layout.form' }] }]), true);
    assert.equal(holdsIntro([{ blocks: [{ kind: 'identity.dashboard' }] }]), false);
    assert.equal(holdsIntro([]), false);
});

test("the button's label is in the viewer's language, else the default's", () => {
    const action = { label: 'Get in touch', href: '/contact' };
    const translations = { de: { title: 'T', slogan: '', action: 'Kontakt' }, ru: { title: 'Т', slogan: '' } };
    assert.deepEqual(introAction({ action, translations }, 'de-AT'), { label: 'Kontakt', href: '/contact' });
    assert.deepEqual(introAction({ action, translations }, 'ru'), action);
    assert.equal(introAction({ action: null, translations }, 'de'), null);
});

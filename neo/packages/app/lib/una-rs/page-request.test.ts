import test from 'node:test';
import assert from 'node:assert/strict';
import { requestedPage } from './page-request.ts';

const page = (params: string) => `/api.php?r=system/get_page_by_request/TemplServicePages&params[]=${params}`;

test('a page request names its path', () => {
    assert.equal(requestedPage(page('posts')), 'posts');
    assert.equal(requestedPage('/api.php?r=system/get_page_by_request/TemplServicePages'), 'home');
    assert.equal(requestedPage('/api.php?r=system/get_menu/TemplServiceMenu'), null);
});

test("the native screen's query, sent as JSON third, reaches the address", () => {
    assert.equal(requestedPage(page('posts&params[]=&params[]={"sort":"top","category":"7"}')), 'posts?sort=top&category=7');
    assert.equal(requestedPage(page('posts&params[]=&params[]=not-json')), 'posts');
    assert.equal(requestedPage(page('posts&params[]=&params[]=["a"]')), 'posts');
});

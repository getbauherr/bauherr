import assert from 'node:assert/strict';
import { createHmac, createVerify, generateKeyPairSync } from 'node:crypto';
import { describe, it } from 'node:test';
import { appAuth, closeReasonLabel, FakeBackend, GithubBackend, githubWebhooks, setStage, Http, parseRelations, patAuth, renderRelations, stageLabel, stageOf, } from '../src/index.js';
import { bodyOf, json, urlOf } from './helpers.js';
const ORDER = ['triage', 'plan', 'build', 'review', 'release', 'done'];
void describe('body convention', () => {
    void it('renders, parses and strips', () => {
        const stored = renderRelations('text', { parent: '1', blockedBy: ['2', '3'], links: ['https://x/y'] });
        const block = '<!-- bauherr:relations -->\nParent: #1\nBlocked by: #2\nBlocked by: #3\nLink: https://x/y\n';
        assert.ok(stored.endsWith(`${block}<!-- /bauherr:relations -->`));
        assert.deepEqual(parseRelations(stored), {
            body: 'text',
            relations: { parent: '1', blockedBy: ['2', '3'], links: ['https://x/y'] },
        });
    });
    void it('replaces rather than duplicates; empty relations remove the block', () => {
        const once = renderRelations('t', { parent: '1', blockedBy: [], links: [] });
        assert.equal(renderRelations(once, { parent: '2', blockedBy: [], links: [] }).match(/<!-- bauherr:relations -->/g)?.length, 1);
        assert.equal(renderRelations(once, { parent: null, blockedBy: [], links: [] }), 't');
        assert.deepEqual(parseRelations('plain'), { body: 'plain', relations: { parent: null, blockedBy: [], links: [] } });
    });
});
void describe('stage helpers', () => {
    void it('labels', () => {
        assert.equal(stageLabel('plan'), 'bauherr:stage:plan');
        assert.equal(closeReasonLabel('duplicate'), 'bauherr:close-reason:duplicate');
        assert.equal(stageOf(['x', 'bauherr:stage:build'], ORDER), 'build');
        assert.equal(stageOf(['x'], ORDER), null);
    });
    void it('the later stage wins when a Ticket carries two stage labels', () => {
        assert.equal(stageOf(['bauherr:stage:release', 'bauherr:stage:review'], ORDER), 'release');
        assert.equal(stageOf(['bauherr:stage:review', 'bauherr:stage:release'], ORDER), 'release');
    });
    void it('setStage adds before it removes: a failed add keeps the old label', async () => {
        const b = new FakeBackend();
        const ts = b.tickets('a/b');
        const { number } = await ts.create({ title: 't', labels: ['bauherr:stage:review'] });
        b.failNext('addLabels');
        await assert.rejects(setStage(ts, String(number), 'release'));
        assert.deepEqual((await ts.get(String(number))).labels, ['bauherr:stage:review']);
        await setStage(ts, String(number), 'release');
        assert.deepEqual((await ts.get(String(number))).labels, ['bauherr:stage:release']);
    });
});
void describe('http', () => {
    void it('repeats a GET with If-None-Match and answers a 304 from the stored body', async () => {
        const seen = [];
        const responses = [
            new Response(JSON.stringify([{ n: 1 }]), {
                status: 200,
                headers: {
                    etag: 'W/"v1"',
                    'content-type': 'application/json',
                    link: '<https://api.github.com/p2>; rel="last"',
                },
            }),
            new Response(null, { status: 304 }),
            new Response(JSON.stringify([{ n: 2 }]), {
                status: 200,
                headers: { etag: 'W/"v2"', 'content-type': 'application/json' },
            }),
        ];
        const fetch = async (_, init) => {
            seen.push(new Headers(init?.headers).get('if-none-match'));
            return responses.shift();
        };
        const h = new Http({ auth: patAuth('etag-test'), fetch });
        assert.deepEqual(await h.json('GET', '/etag-cache'), [{ n: 1 }]);
        const again = await new Http({ auth: patAuth('etag-test'), fetch }).raw('GET', '/etag-cache');
        assert.equal(again.status, 200);
        assert.match(again.headers.get('link') ?? '', /rel="last"/);
        assert.deepEqual(await again.json(), [{ n: 1 }]);
        assert.deepEqual(await h.json('GET', '/etag-cache'), [{ n: 2 }]);
        assert.deepEqual(seen, [null, 'W/"v1"', 'W/"v1"']);
    });
    void it('keeps conditional answers apart per token and never conditions writes', async () => {
        const seen = [];
        const fetch = async (_, init) => {
            seen.push(new Headers(init?.headers).get('if-none-match'));
            return new Response('{}', { status: 200, headers: { etag: '"same"', 'content-type': 'application/json' } });
        };
        await new Http({ auth: patAuth('token-a'), fetch }).json('GET', '/etag-split');
        await new Http({ auth: patAuth('token-b'), fetch }).json('GET', '/etag-split');
        await new Http({ auth: patAuth('token-a'), fetch }).json('POST', '/etag-split', {});
        assert.deepEqual(seen, [null, null, null]);
    });
    void it('drops the oldest stored answers once their total size passes the byte cap', async () => {
        const seen = new Map();
        const big = JSON.stringify({ pad: 'x'.repeat(900_000) });
        const fetch = async (url, init) => {
            seen.set(String(url), new Headers(init?.headers).get('if-none-match'));
            return new Response(big, { status: 200, headers: { etag: '"big"', 'content-type': 'application/json' } });
        };
        const h = new Http({ auth: patAuth('byte-cap'), fetch, baseUrl: 'https://cap.test' });
        for (let i = 0; i < 40; i++)
            await h.json('GET', `/${i}`);
        await h.json('GET', '/0');
        await h.json('GET', '/39');
        assert.equal(seen.get('https://cap.test/0'), null);
        assert.equal(seen.get('https://cap.test/39'), '"big"');
    });
    void it('backs off on 429 / 403 with Retry-After, then succeeds', async () => {
        const sleeps = [];
        const responses = [
            new Response('slow', { status: 429, headers: { 'retry-after': '2' } }),
            new Response('abuse', { status: 403, headers: { 'retry-after': '5' } }),
            json({ ok: true }),
        ];
        const h = new Http({
            auth: patAuth('t'),
            fetch: async () => responses.shift(),
            sleep: async (ms) => void sleeps.push(ms),
        });
        assert.deepEqual(await h.json('GET', '/x'), { ok: true });
        assert.deepEqual(sleeps, [2000, 5000]);
    });
    void it('plain 403 (no rate limit) throws immediately; retries are bounded', async () => {
        let calls = 0;
        const h = new Http({
            auth: patAuth('t'),
            fetch: async () => (calls++, new Response('no', { status: 403 })),
            sleep: async () => { },
        });
        await assert.rejects(h.json('GET', '/x'), /403/);
        assert.equal(calls, 1);
        calls = 0;
        const h2 = new Http({
            auth: patAuth('t'),
            fetch: async () => (calls++, new Response('', { status: 429, headers: { 'retry-after': '1' } })),
            sleep: async () => { },
            maxRetries: 2,
        });
        await assert.rejects(h2.json('GET', '/x'), /429/);
        assert.equal(calls, 3);
    });
    void it('follows Link rel=next', async () => {
        const urls = [];
        const h = new Http({
            auth: patAuth('t'),
            baseUrl: 'https://api.test',
            fetch: async (u) => {
                urls.push(urlOf(u));
                return urlOf(u).endsWith('/p1')
                    ? json([1], {
                        headers: { link: '<https://api.test/p2?after=abc>; rel="next", <https://api.test/p9>; rel="last"' },
                    })
                    : json([2]);
            },
        });
        assert.deepEqual(await h.paginate('/p1'), [1, 2]);
        assert.deepEqual(urls, ['https://api.test/p1', 'https://api.test/p2?after=abc']);
    });
});
void describe('github poll request shape', () => {
    const run = async (cursor) => {
        const urls = [];
        const b = new GithubBackend({
            auth: patAuth('t'),
            fetch: async (u) => {
                urls.push(urlOf(u));
                return json([
                    {
                        number: 1,
                        html_url: 'u',
                        title: 't',
                        state: 'open',
                        labels: [],
                        assignee: null,
                        updated_at: '2026-10-29T10:00:00Z',
                    },
                    {
                        number: 2,
                        html_url: 'u',
                        title: 'pr',
                        state: 'open',
                        labels: [],
                        assignee: null,
                        updated_at: '2026-10-29T11:00:00Z',
                        pull_request: {},
                    },
                ]);
            },
        });
        const r = await b.tickets('o/r').poll(cursor);
        return { url: new URL(urls[0]), r };
    };
    void it('omits since for null cursor, filters PRs', async () => {
        const { url, r } = await run(null);
        assert.equal(url.searchParams.has('since'), false);
        assert.deepEqual(['all', 'updated', 'asc'], [url.searchParams.get('state'), url.searchParams.get('sort'), url.searchParams.get('direction')]);
        assert.deepEqual(r.changes.map((c) => c.id), ['1']);
        assert.equal(r.next, '2026-10-29T10:00:00Z');
    });
    void it('sends since in UTC with trailing Z', async () => {
        assert.equal((await run('2026-10-29T12:58:00.000+00:00')).url.searchParams.get('since'), '2026-10-29T12:58:00Z');
        assert.equal((await run('2026-10-29T12:58:00')).url.searchParams.get('since')?.endsWith('Z'), true);
    });
});
void describe('webhooks.verify', () => {
    const webhooks = githubWebhooks(new Http({ auth: patAuth('t') }));
    const sig = (body, secret) => `sha256=${createHmac('sha256', secret).update(body).digest('hex')}`;
    void it('accepts valid, rejects tampered / missing', () => {
        assert.equal(webhooks.verify('{"a":1}', sig('{"a":1}', 's'), 's'), true);
        assert.equal(webhooks.verify('{"a":2}', sig('{"a":1}', 's'), 's'), false);
        assert.equal(webhooks.verify('{"a":1}', sig('{"a":1}', 'x'), 's'), false);
        assert.equal(webhooks.verify('{"a":1}', undefined, 's'), false);
        assert.equal(webhooks.verify('{"a":1}', 'sha256=short', 's'), false);
    });
});
void describe('appAuth (fake key, fake GitHub)', () => {
    const { privateKey, publicKey } = generateKeyPairSync('rsa', { modulusLength: 2048 });
    const pem = privateKey.export({ type: 'pkcs8', format: 'pem' });
    void it('signs an RS256 JWT, mints an installation token and caches it until near expiry', async () => {
        let clock = Date.parse('2026-10-29T12:00:00Z');
        const calls = [];
        const auth = appAuth({
            appId: 42,
            installationId: 7,
            privateKeyPem: pem,
            now: () => clock,
            fetch: async (u, init) => {
                calls.push({ url: urlOf(u), auth: String((init?.headers).authorization) });
                return json({ token: `ghs_${calls.length}`, expires_at: new Date(clock + 3600_000).toISOString() }, { status: 201 });
            },
        });
        assert.equal(auth.kind, 'app');
        assert.equal(await auth.token(), 'ghs_1');
        clock += 30 * 60_000;
        assert.equal(await auth.token(), 'ghs_1');
        clock += 26 * 60_000;
        assert.equal(await auth.token(), 'ghs_2');
        assert.equal(calls[0].url, 'https://api.github.com/app/installations/7/access_tokens');
        const [h, p, s] = calls[0].auth.replace('Bearer ', '').split('.');
        assert.deepEqual(JSON.parse(Buffer.from(h, 'base64url').toString()), { alg: 'RS256', typ: 'JWT' });
        const claims = JSON.parse(Buffer.from(p, 'base64url').toString());
        assert.equal(claims.iss, '42');
        assert.ok(claims.exp - claims.iat <= 600);
        assert.ok(createVerify('RSA-SHA256').update(`${h}.${p}`).verify(publicKey, Buffer.from(s, 'base64url')));
    });
});
void describe('github reopen', () => {
    void it('PATCHes the issue state to open', async () => {
        const calls = [];
        const b = new GithubBackend({
            auth: patAuth('t'),
            fetch: async (u, init) => {
                calls.push({
                    method: String(init?.method),
                    url: new URL(urlOf(u)).pathname,
                    body: bodyOf(init),
                });
                return json({});
            },
        });
        await b.tickets('o/r').reopen('7');
        assert.deepEqual(calls, [{ method: 'PATCH', url: '/repos/o/r/issues/7', body: { state: 'open' } }]);
    });
});

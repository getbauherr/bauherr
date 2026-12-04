import { timedFetch } from './http.js';
import { IDEMPOTENT_METHODS, sendWithRetry } from './retry.js';
import { num, wire } from './wire.js';
/** Personal / group service-account access token (scope `api`), sent as `PRIVATE-TOKEN`. */
export const gitlabPat = (token) => ({ token: async () => token });
const enc = encodeURIComponent;
const REPORTER = 20;
export class GitlabError extends Error {
    status;
    constructor(status, method, path, detail) {
        super(`GitLab ${method} ${path} -> ${status}: ${detail.slice(0, 300)}`);
        this.status = status;
    }
}
/** Minimal REST client: `Link rel="next"` pagination, backoff on 429 honouring Retry-After. */
export class GitlabHttp {
    o;
    base;
    doFetch;
    kit;
    constructor(o) {
        this.o = o;
        this.base = `${(o.baseUrl ?? 'https://gitlab.com').replace(/\/+$/, '')}/api/v4`;
        this.doFetch = o.fetch ?? fetch;
        this.kit = {
            sleep: o.sleep ?? ((ms) => new Promise((r) => setTimeout(r, ms))),
            maxRetries: o.maxRetries ?? 3,
            random: o.random ?? Math.random,
            budgetKey: o.budgetKey,
        };
    }
    async raw(method, path, body, opts = {}) {
        const url = path.startsWith('http') ? path : this.base + path;
        const res = await sendWithRetry(this.kit, {
            forge: 'GitLab',
            method,
            path,
            idempotent: opts.idempotent ?? IDEMPOTENT_METHODS.includes(method),
            send: async () => timedFetch(this.doFetch, url, {
                cache: 'no-store',
                method,
                headers: {
                    'private-token': await this.o.auth.token(),
                    accept: 'application/json',
                    'user-agent': 'bauherr',
                    ...(body === undefined ? {} : { 'content-type': 'application/json' }),
                },
                body: body === undefined ? undefined : JSON.stringify(body),
            }, this.o.timeoutMs),
        });
        if (!res.ok)
            throw new GitlabError(res.status, method, path, await res.text());
        return res;
    }
    async json(method, path, body, opts) {
        const res = await this.raw(method, path, body, opts);
        return (res.status === 204 ? undefined : await res.json());
    }
    members = new Map();
    trusted(project, userId) {
        if (userId === undefined)
            return Promise.resolve(false);
        const key = `${project}/${userId}`;
        let known = this.members.get(key);
        if (!known) {
            known = this.json('GET', `/projects/${enc(project)}/members/all/${userId}`).then((member) => num(wire(member).access_level) >= REPORTER, (e) => {
                if (e instanceof GitlabError && e.status === 404)
                    return false;
                this.members.delete(key);
                throw e;
            });
            this.members.set(key, known);
        }
        return known;
    }
    async paginate(path) {
        const out = [];
        let next = path;
        while (next) {
            const res = await this.raw('GET', next);
            out.push(...(await res.json()));
            next = /<([^>]+)>;\s*rel="next"/.exec(res.headers.get('link') ?? '')?.[1];
            if (next && new URL(next, this.base).origin !== new URL(this.base).origin) {
                throw new GitlabError(0, 'GET', path, `refusing to follow a Link to another origin: ${new URL(next, this.base).origin}`);
            }
        }
        return out;
    }
}

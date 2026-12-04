import { readFileSync } from 'node:fs';
import { GitlabBackend, gitlabPat } from '../src/index.js';
import { bodyOf, json, urlOf } from './helpers.js';
export const fx = (name) => JSON.parse(readFileSync(new URL(`../../test/fixtures/gitlab/${name}.json`, import.meta.url), 'utf8'));
export const fxObject = (name) => fx(name);
export const API = 'https://gitlab.test/api/v4';
export const P = '/projects/g%2Fp';
export const setup = (handler, sleeps = []) => {
    const calls = [];
    const b = new GitlabBackend({
        auth: gitlabPat('tok'),
        baseUrl: 'https://gitlab.test/',
        sleep: async (ms) => void sleeps.push(ms),
        fetch: async (u, init) => {
            const path = urlOf(u).slice(API.length);
            const body = bodyOf(init);
            calls.push({ method: init?.method ?? 'GET', path, body, token: new Headers(init?.headers).get('private-token') });
            const r = handler(init?.method ?? 'GET', path, body);
            return r instanceof Response ? r : json(r);
        },
    });
    return { b, calls, ts: b.tickets('g/p'), forge: b.forge };
};

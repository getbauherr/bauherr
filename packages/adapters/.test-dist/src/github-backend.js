import { createHmac, timingSafeEqual } from 'node:crypto';
import { linkLabel } from './contracts.js';
import { GithubApi } from './github-api.js';
import { GithubReleases } from './github-releases.js';
import { GithubTickets } from './github-tickets.js';
import { idText, wire } from './wire.js';
export const githubWebhooks = (h) => ({
    async register(repo, o) {
        const hook = await h.json('POST', `/repos/${repo}/hooks`, {
            name: 'web',
            active: true,
            events: o.events,
            config: { url: o.url, content_type: 'json', secret: o.secret },
        });
        return { id: idText(wire(hook).id) };
    },
    verify(rawBody, signature, secret) {
        if (!signature)
            return false;
        const expected = Buffer.from(`sha256=${createHmac('sha256', secret).update(rawBody).digest('hex')}`);
        const got = Buffer.from(signature);
        return got.length === expected.length && timingSafeEqual(got, expected);
    },
});
class GithubForge extends GithubReleases {
    webhooks;
    constructor(h, auth) {
        super(h, auth);
        this.webhooks = githubWebhooks(h);
    }
    linkLabel = (pr) => linkLabel('github', pr.number);
}
export class GithubBackend {
    capabilities = {
        attachments: false,
        nativeSubTickets: true,
        nativeBlocking: true,
        webhooks: true,
    };
    forge;
    http;
    constructor(o) {
        this.http = new GithubApi(o);
        this.forge = new GithubForge(this.http, o.auth);
    }
    tickets(repo) {
        return new GithubTickets(this.http, repo);
    }
}

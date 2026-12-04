import { linkLabel } from './contracts.js';
import { GitlabApi } from './gitlab-api.js';
import { GitlabReleases } from './gitlab-releases.js';
import { GitlabTickets } from './gitlab-tickets.js';
class GitlabForge extends GitlabReleases {
    linkLabel = (pr) => linkLabel('gitlab', pr.number);
}
export class GitlabBackend {
    capabilities = {
        attachments: false,
        nativeSubTickets: false,
        nativeBlocking: false,
        webhooks: false,
    };
    forge;
    http;
    constructor(o) {
        this.http = new GitlabApi(o);
        this.forge = new GitlabForge(this.http, o.sleep ?? ((ms) => new Promise((r) => setTimeout(r, ms))));
    }
    tickets(repo) {
        return new GitlabTickets(this.http, repo);
    }
}

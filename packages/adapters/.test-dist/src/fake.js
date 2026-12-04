import { makeFakeForge } from './fake-forge.js';
import { FakeTickets } from './fake-tickets.js';
/** In-memory Backend. `native` = relations as fields; otherwise body convention + close-reason labels. */
export class FakeBackend {
    opts;
    capabilities;
    forge;
    ticketSources = new Map();
    repos = new Map();
    actingAs = 'factory';
    login = 'factory';
    tick = 0;
    seq = 0;
    constructor(opts = {
        native: true,
    }) {
        this.opts = opts;
        this.capabilities = {
            attachments: false,
            nativeSubTickets: opts.native,
            nativeBlocking: opts.native,
            webhooks: false,
        };
        this.forge = makeFakeForge(this, {
            repo: (name) => this.repo(name),
            repoNames: () => [...this.repos.keys()],
            nextSeq: () => ++this.seq,
        });
    }
    nextNumber(repo) {
        return ++this.repo(repo).issued;
    }
    isTrusted(login) {
        return this.opts.trusted === undefined || this.opts.trusted.includes(login);
    }
    isBot(login) {
        return this.opts.bots?.includes(login) ?? false;
    }
    hideTicket(repo, number, hidden = true) {
        this.tickets(repo).hide(number, hidden);
    }
    touchPr(pr) {
        pr.updatedAt = this.now();
        if (pr.state === 'open')
            delete pr.closedAt;
        else
            pr.closedAt = pr.updatedAt;
    }
    now() {
        return new Date(Date.UTC(2026, 0, 1) + ++this.tick * 1000).toISOString().replace('.000Z', 'Z');
    }
    tickets(repo) {
        let ts = this.ticketSources.get(repo);
        if (!ts)
            this.ticketSources.set(repo, (ts = new FakeTickets(this, repo)));
        return ts;
    }
    commit(repo, branch, path, content) {
        const b = this.repo(repo).branches.get(branch);
        if (!b)
            throw new Error(`no branch ${branch}`);
        b.files.set(path, content);
        b.sha = `sha${++this.seq}`;
        this.repo(repo).snapshots.set(b.sha, new Map(b.files));
        for (const p of this.repo(repo).prs) {
            if (p.head !== branch)
                continue;
            delete p.mergeable;
            delete p.behind;
            this.touchPr(p);
        }
        return b.sha;
    }
    failNext(op, times = 1) {
        this.failures[op] = times;
    }
    failures = { addLabels: 0, removeLabels: 0 };
    maybeFail(op) {
        if (this.failures[op]-- > 0)
            throw Object.assign(new Error('503'), { status: 503 });
    }
    setMergeable(repo, number, value) {
        this.setPullRequest(repo, number, { mergeable: value });
    }
    setBehind(repo, number, value) {
        this.setPullRequest(repo, number, { behind: value });
    }
    merge(repo, number) {
        const r = this.repo(repo);
        const pr = r.prs.find((p) => p.number === number);
        if (!pr)
            throw new Error(`no PR ${number}`);
        pr.state = 'merged';
        this.touchPr(pr);
        pr.mergeSha = `merge${++this.seq}`;
        return pr.mergeSha;
    }
    close(repo, number) {
        const pr = this.repo(repo).prs.find((p) => p.number === number);
        if (!pr)
            throw new Error(`no PR ${number}`);
        pr.state = 'closed';
        this.touchPr(pr);
    }
    setChecks(repo, sha, checks) {
        this.repo(repo).checks.set(sha, checks);
    }
    setRerunChecks(repo, sha, checks) {
        this.repo(repo).rerunChecks.set(sha, checks);
    }
    reruns(repo) {
        return this.repo(repo).reruns;
    }
    reviews(repo) {
        return this.repo(repo).reviews;
    }
    setPullRequest(repo, number, patch) {
        const pr = this.repo(repo).prs.find((p) => p.number === number);
        if (!pr)
            throw new Error(`no PR ${number}`);
        Object.assign(pr, patch);
        this.touchPr(pr);
    }
    setCommitDate(repo, sha, iso) {
        this.repo(repo).commitDates.set(sha, iso);
    }
    addRelease(repo, o) {
        const r = this.repo(repo);
        if (o.contains)
            r.contains.set(o.tag, o.contains);
        const rel = {
            id: String(++this.seq),
            tag: o.tag,
            sha: o.sha,
            name: o.tag,
            body: o.body ?? '',
            url: `https://fake/${repo}/releases/tag/${o.tag}`,
            prerelease: !!o.prerelease,
            ...(o.draft ? { draft: true } : {}),
            createdAt: new Date(o.createdAt ?? Date.now()).toISOString(),
        };
        r.releases.push(rel);
        return rel;
    }
    addTag(repo, tag, sha) {
        const r = this.repo(repo);
        r.tags.push(tag);
        if (sha)
            r.tagShas.set(tag, sha);
    }
    listReleases(repo) {
        return [...this.repo(repo).releases];
    }
    deployStarts(repo) {
        return [...this.repo(repo).deployStarts];
    }
    setAncestors(repo, head, shas) {
        this.repo(repo).ancestors.set(head, shas);
    }
    setCommits(repo, commits) {
        this.repo(repo).commits = commits;
    }
    setQueueSupport(repo, value) {
        this.repo(repo).queueSupport = value;
    }
    setRequiredChecks(repo, names) {
        this.repo(repo).requiredChecks = names;
    }
    setBranchProtected(repo, value) {
        this.repo(repo).branchProtected = value;
    }
    setDeployment(repo, environment, deployment) {
        const { deployments } = this.repo(repo);
        if (deployment)
            deployments.set(environment, deployment);
        else
            deployments.delete(environment);
    }
    setCommitEndpoint(repo, value) {
        this.repo(repo).commitEndpoint = value;
    }
    setCanWrite(repo, value) {
        this.repo(repo).canWrite = value;
    }
    advanceQueue(repo, o = {}) {
        const r = this.repo(repo);
        const n = r.queue.shift();
        if (n === undefined)
            return null;
        if (!o.fail?.includes(n))
            this.merge(repo, n);
        return n;
    }
    repo(name) {
        let r = this.repos.get(name);
        if (!r) {
            r = {
                defaultBranch: 'main',
                branches: new Map([['main', { sha: `sha${++this.seq}`, files: new Map() }]]),
                prs: [],
                checks: new Map(),
                rerunChecks: new Map(),
                reruns: [],
                reviews: [],
                resolvedThreads: new Set(),
                commitDates: new Map(),
                releases: [],
                tags: [],
                tagShas: new Map(),
                contains: new Map(),
                commits: [],
                ancestors: new Map(),
                queueSupport: false,
                requiredChecks: [],
                branchProtected: false,
                deployments: new Map(),
                deployStarts: [],
                commitEndpoint: false,
                canWrite: true,
                queue: [],
                issued: 0,
                snapshots: new Map(),
            };
            r.snapshots.set(r.branches.get('main').sha, new Map());
            this.repos.set(name, r);
        }
        return r;
    }
}

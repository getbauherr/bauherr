import { closingIssues } from './closing-issues.js';
export const fakePullOps = (kit) => ({
    openPullRequest: async (repo, pr) => {
        const r = kit.repoOf(repo);
        const number = kit.b.nextNumber(repo);
        const created = {
            number,
            url: `https://github.com/${repo}/pull/${number}`,
            title: pr.title,
            body: pr.body ?? '',
            state: 'open',
            head: pr.head,
            base: pr.base,
            headSha: kit.sha(r, pr.head),
            headRepo: repo,
            baseRepo: repo,
            draft: false,
            author: kit.b.actingAs,
            authorTrusted: kit.b.isTrusted(kit.b.actingAs),
            authorIsBot: kit.b.isBot(kit.b.actingAs),
            createdAt: kit.b.now(),
            updatedAt: '',
            labels: [],
            assignees: [],
            closes: closingIssues(pr.body ?? ''),
        };
        created.updatedAt = created.createdAt;
        r.prs.push(created);
        return created;
    },
    getPullRequest: async (repo, n) => {
        return kit.find(repo, n);
    },
    closePullRequest: async (repo, n) => {
        const pr = kit.find(repo, n);
        if (pr.state === 'open')
            kit.b.close(repo, n);
    },
    commentOnPullRequest: async (repo, n, body) => {
        return kit.post(repo, n, body);
    },
    markPullRequestReady: async (repo, n) => {
        kit.find(repo, n).draft = false;
    },
    retargetPullRequest: async (repo, n, base) => {
        const pr = kit.find(repo, n);
        if (pr.state !== 'open')
            throw new Error(`PR ${n} is ${pr.state}`);
        pr.base = base;
    },
});

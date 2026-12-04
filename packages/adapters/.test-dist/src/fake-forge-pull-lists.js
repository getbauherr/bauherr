export const fakePullListOps = (kit) => ({
    listPullRequests: async (repo, state = 'open', head) => {
        return kit
            .repoOf(repo)
            .prs.filter((p) => (state === 'all' || (state === 'open') === (p.state === 'open')) && (!head || p.head === head));
    },
    listOpenPullRequests: async (repo, page, perPage) => {
        return kit
            .repoOf(repo)
            .prs.filter((p) => p.state === 'open')
            .sort((a, b) => b.updatedAt.localeCompare(a.updatedAt) || b.number - a.number)
            .slice((page - 1) * perPage, page * perPage);
    },
    listMergedPullRequests: async (repo, limit) => {
        return kit
            .repoOf(repo)
            .prs.filter((p) => p.state === 'merged')
            .slice(-limit)
            .reverse();
    },
    listPullRequestComments: async (repo, n) => {
        kit.find(repo, n);
        return kit.commentsOf(repo, n);
    },
    listPullRequestFiles: async (repo, n) => {
        const r = kit.repoOf(repo);
        const pr = kit.find(repo, n);
        const base = r.branches.get(pr.base)?.files ?? new Map();
        const out = [];
        for (const [filename, content] of r.branches.get(pr.head)?.files ?? []) {
            const old = base.get(filename);
            if (old === content)
                continue;
            out.push({
                filename,
                status: old === undefined ? 'added' : 'modified',
                additions: content.split('\n').length,
                deletions: old === undefined ? 0 : old.split('\n').length,
            });
        }
        return out;
    },
});

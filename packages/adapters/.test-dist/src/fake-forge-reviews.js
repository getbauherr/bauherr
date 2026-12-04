export const fakeReviewOps = (kit) => ({
    reviewPullRequest: async (repo, n, review) => {
        kit.repoOf(repo).reviews.push({ number: n, ...review });
        return kit.post(repo, n, review.body);
    },
    listReviewThreads: async (repo, n) => {
        kit.find(repo, n);
        const r = kit.repoOf(repo);
        return r.reviews.flatMap((x, i) => x.number === n
            ? x.comments.map((c, j) => ({
                id: `${i}.${j}`,
                body: c.body,
                resolved: r.resolvedThreads.has(`${i}.${j}`),
            }))
            : []);
    },
    resolveReviewThread: async (repo, n, threadId) => {
        kit.find(repo, n);
        kit.repoOf(repo).resolvedThreads.add(threadId);
    },
    listChecks: async (repo, sha) => {
        return kit.repoOf(repo).checks.get(sha) ?? [];
    },
    rerunFailed: async (repo, checks) => {
        const r = kit.repoOf(repo);
        r.reruns.push(checks);
        for (const [sha, next] of r.rerunChecks)
            r.checks.set(sha, next);
        r.rerunChecks.clear();
        return checks.length > 0 && checks.every((c) => c.runId);
    },
});

export const fakeBranchOps = (kit) => ({
    listRepositories: async () => {
        return kit.access.repoNames().map((n) => kit.view(n, n));
    },
    getRepository: async (repo) => {
        return kit.view(repo, repo);
    },
    listBranches: async (repo) => {
        return [...kit.repoOf(repo).branches].map(([name, b]) => ({ name, sha: b.sha }));
    },
    getBranch: async (repo, name) => {
        const b = kit.repoOf(repo).branches.get(name);
        return b ? { name, sha: b.sha } : null;
    },
    createBranch: async (repo, name, from) => {
        const r = kit.repoOf(repo);
        const src = r.branches.get(from ?? r.defaultBranch);
        if (!src)
            throw new Error(`no branch ${from}`);
        if (r.branches.has(name))
            throw new Error(`branch exists ${name}`);
        r.branches.set(name, { sha: src.sha, files: new Map(src.files) });
        return { name, sha: src.sha };
    },
    resetBranch: async (repo, branch, at) => {
        const r = kit.repoOf(repo);
        const files = r.snapshots.get(at);
        if (!files)
            throw new Error(`no commit ${at}`);
        r.branches.set(branch, { sha: at, files: new Map(files) });
    },
    deleteBranch: async (repo, branch) => {
        kit.repoOf(repo).branches.delete(branch);
    },
});

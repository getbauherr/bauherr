export const makeFakeKit = (b, access) => {
    const comments = new Map();
    const kit = {
        b,
        access,
        repoOf: (name) => access.repo(name),
        sha: (r, branch) => r.branches.get(branch)?.sha ?? '',
        find: (repo, n) => {
            const pr = access.repo(repo).prs.find((p) => p.number === n);
            if (!pr)
                throw new Error(`no PR ${n}`);
            if (pr.state === 'open')
                pr.headSha = kit.sha(access.repo(repo), pr.head) || pr.headSha;
            return pr;
        },
        post: (repo, n, body) => {
            kit.find(repo, n);
            const at = b.now();
            const c = { id: String(access.nextSeq()), author: b.actingAs, body, createdAt: at, updatedAt: at };
            comments.set(`${repo}#${n}`, [...(comments.get(`${repo}#${n}`) ?? []), c]);
            return c;
        },
        commentsOf: (repo, n) => comments.get(`${repo}#${n}`) ?? [],
        view: (repo, name) => ({
            fullName: name,
            defaultBranch: access.repo(repo).defaultBranch,
            private: true,
            url: `https://fake/${name}`,
        }),
    };
    return kit;
};

export const fakeDraftOps = (kit) => ({
    draftRelease: async (repo, o) => {
        const r = kit.repoOf(repo);
        const known = r.releases.find((x) => x.tag === o.tag);
        if (known)
            return { ...known };
        r.tags = r.tags.filter((t) => t !== o.tag);
        return kit.b.addRelease(repo, { tag: o.tag, sha: o.sha, body: o.body, draft: true });
    },
    publishRelease: async (repo, id, o) => {
        const rel = kit.repoOf(repo).releases.find((r) => r.id === id);
        if (!rel)
            throw new Error(`no release ${id}`);
        delete rel.draft;
        rel.body = o.body;
        return { ...rel };
    },
    startDeploy: async (repo, o) => {
        kit.repoOf(repo).deployStarts.push(o);
    },
});

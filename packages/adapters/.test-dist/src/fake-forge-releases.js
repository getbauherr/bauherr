const isPublic = (release) => !release.draft;
export const fakeReleaseOps = (kit) => ({
    findRelease: async (repo, o) => {
        return (kit
            .repoOf(repo)
            .releases.filter(isPublic)
            .find((r) => r.sha === o.sha || kit.repoOf(repo).contains.get(r.tag)?.includes(o.sha)) ?? null);
    },
    createRelease: async (repo, o) => {
        const r = kit.repoOf(repo);
        if (r.releases.some((x) => x.tag === o.tag))
            throw new Error(`tag exists ${o.tag}`);
        const sha = r.tagShas.get(o.tag) ?? o.sha;
        r.tags = r.tags.filter((t) => t !== o.tag);
        return kit.b.addRelease(repo, { ...o, sha, createdAt: r.commitDates.get(sha) });
    },
    listReleases: async (repo) => {
        return kit.repoOf(repo).releases.filter(isPublic).reverse();
    },
    releaseByTag: async (repo, tag) => {
        return kit.repoOf(repo).releases.filter(isPublic).find((r) => r.tag === tag) ?? null;
    },
    updateRelease: async (repo, id, o) => {
        const rel = kit.repoOf(repo).releases.find((r) => r.id === id);
        if (!rel)
            throw new Error(`no release ${id}`);
        rel.body = o.body;
        return { ...rel };
    },
    latestRelease: async (repo) => {
        return kit.repoOf(repo).releases.findLast((r) => !r.prerelease && isPublic(r)) ?? null;
    },
    tagSha: async (repo, tag) => {
        return kit.repoOf(repo).releases.find((r) => r.tag === tag)?.sha ?? kit.repoOf(repo).tagShas.get(tag) ?? null;
    },
    listTags: async (repo) => {
        return [...kit.repoOf(repo).releases.map((r) => r.tag), ...kit.repoOf(repo).tags];
    },
    listCommits: async (repo) => {
        return kit.repoOf(repo).commits;
    },
});

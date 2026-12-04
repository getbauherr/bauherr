import { IDEMPOTENT } from './retry.js';
import { Conflict } from './contracts.js';
import { GitlabError } from './gitlab.js';
import { gitlabRepository } from './gitlab-mappers.js';
import { field, get, list, text, wire } from './wire.js';
const enc = encodeURIComponent;
const ignoreMissing = (e) => {
    if (!(e instanceof GitlabError && e.status === 404))
        throw e;
};
/** Repositories, branches, files and git data: the part of the GitLab forge the other parts build on. */
export class GitlabForgeBase {
    h;
    constructor(h) {
        this.h = h;
    }
    async listRepositories() {
        return (await this.h.paginate('/projects?membership=true&per_page=100')).map(gitlabRepository);
    }
    async getRepository(repo) {
        return gitlabRepository(await this.h.json('GET', `/projects/${enc(repo)}`));
    }
    async listBranches(repo) {
        return (await this.h.paginate(`/projects/${enc(repo)}/repository/branches?per_page=100`)).map((b) => ({
            name: field(b, 'name'),
            sha: field(get(b, 'commit'), 'id'),
        }));
    }
    async getBranch(repo, name) {
        try {
            const b = await this.h.json('GET', `/projects/${enc(repo)}/repository/branches/${enc(name)}`);
            return { name, sha: field(get(b, 'commit'), 'id') };
        }
        catch (e) {
            if (e.status === 404)
                return null;
            throw e;
        }
    }
    async createBranch(repo, name, from) {
        const ref = from ?? (await this.getRepository(repo)).defaultBranch;
        const b = await this.h.json('POST', `/projects/${enc(repo)}/repository/branches?branch=${enc(name)}&ref=${enc(ref)}`);
        return { name, sha: field(get(b, 'commit'), 'id') };
    }
    async resetBranch(repo, branch, sha) {
        const url = `/projects/${enc(repo)}/repository/branches/${enc(branch)}`;
        await this.h.json('DELETE', url, undefined, IDEMPOTENT).catch(ignoreMissing);
        await this.h.json('POST', `/projects/${enc(repo)}/repository/branches?branch=${enc(branch)}&ref=${enc(sha)}`);
    }
    async deleteBranch(repo, branch) {
        const url = `/projects/${enc(repo)}/repository/branches/${enc(branch)}`;
        await this.h.json('DELETE', url, undefined, IDEMPOTENT).catch(ignoreMissing);
    }
    async isBranchProtected(repo, branch) {
        try {
            await this.h.json('GET', `/projects/${enc(repo)}/protected_branches/${enc(branch)}`);
            return true;
        }
        catch (e) {
            if (e instanceof GitlabError && e.status === 404)
                return false;
            if (e instanceof GitlabError && (e.status === 401 || e.status === 403))
                return null;
            throw e;
        }
    }
    async requiredChecks() {
        return [];
    }
    async isAncestor(repo, base, head) {
        const baseSha = field(await this.h.json('GET', `/projects/${enc(repo)}/repository/commits/${enc(base)}`), 'id');
        const mergeBase = await this.h.json('GET', `/projects/${enc(repo)}/repository/merge_base?refs[]=${enc(base)}&refs[]=${enc(head)}`);
        return field(mergeBase, 'id') === baseSha;
    }
    async compare(repo, base, head) {
        const r = await this.h.json('GET', `/projects/${enc(repo)}/repository/compare?from=${enc(base)}&to=${enc(head)}`);
        return list(wire(r).diffs)
            .map((d) => `--- a/${field(d, 'old_path')}\n+++ b/${field(d, 'new_path')}\n${field(d, 'diff')}`)
            .join('\n');
    }
    async getCommitDate(repo, sha) {
        return field(await this.h.json('GET', `/projects/${enc(repo)}/repository/commits/${enc(sha)}`), 'committed_date');
    }
    file(repo, path, ref) {
        return this.h.json('GET', `/projects/${enc(repo)}/repository/files/${enc(path)}?ref=${enc(ref)}`);
    }
    async fileExists(repo, path, ref) {
        try {
            await this.file(repo, path, ref);
            return true;
        }
        catch (e) {
            if (e instanceof GitlabError && e.status === 404)
                return false;
            throw e;
        }
    }
    async countIssueForms(repo, ref) {
        const dir = enc('.gitlab/issue_templates');
        let entries;
        try {
            entries = await this.h.json('GET', `/projects/${enc(repo)}/repository/tree?path=${dir}&ref=${enc(ref)}`);
        }
        catch (e) {
            if (e instanceof GitlabError && e.status === 404)
                return 0;
            throw e;
        }
        return list(entries).filter((f) => field(f, 'type') === 'blob' && field(f, 'name').endsWith('.md')).length;
    }
    async listFiles(repo, ref) {
        const c = await this.h.json('GET', `/projects/${enc(repo)}/repository/commits/${enc(ref ?? (await this.getRepository(repo)).defaultBranch)}`);
        const tree = await this.h.paginate(`/projects/${enc(repo)}/repository/tree?ref=${enc(field(c, 'id'))}&recursive=true&per_page=100`);
        return {
            commit: field(c, 'id'),
            paths: tree.filter((t) => wire(t).type === 'blob').map((t) => field(t, 'path')),
        };
    }
    async getFile(repo, path, ref) {
        const f = wire(await this.file(repo, path, ref ?? (await this.getRepository(repo)).defaultBranch));
        return { content: Buffer.from(text(f.content), 'base64').toString('utf8'), sha: text(f.blob_id) };
    }
    async putFile(repo, o) {
        const cur = await this.file(repo, o.path, o.branch).catch((e) => {
            if (e instanceof GitlabError && e.status === 404)
                return null;
            throw e;
        });
        if (o.expectSha !== undefined && (cur ? field(cur, 'blob_id') : '') !== o.expectSha) {
            throw new Conflict(`${o.path} changed`);
        }
        try {
            await this.h.json(cur ? 'PUT' : 'POST', `/projects/${enc(repo)}/repository/files/${enc(o.path)}`, {
                branch: o.branch,
                content: o.content,
                commit_message: o.message,
                ...(cur ? { last_commit_id: field(cur, 'last_commit_id') } : {}),
            });
        }
        catch (e) {
            if (e instanceof GitlabError && (e.status === 400 || e.status === 409))
                throw new Conflict(e.message);
            throw e;
        }
        return { sha: field(await this.file(repo, o.path, o.branch), 'blob_id') };
    }
}

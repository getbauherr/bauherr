import { parseRelations, renderRelations } from './body-convention.js';
import { closeReasonLabel } from './stage.js';
export class FakeTickets {
    b;
    repo;
    items = new Map();
    hidden = new Set();
    constructor(b, repo) {
        this.b = b;
        this.repo = repo;
    }
    hide(number, hidden) {
        if (hidden)
            this.hidden.add(number);
        else
            this.hidden.delete(number);
    }
    visible() {
        return [...this.items.values()].filter((t) => !this.hidden.has(t.number));
    }
    t(id) {
        const t = this.items.get(Number(id));
        if (!t || this.hidden.has(t.number))
            throw new Error(`no ticket ${id}`);
        return t;
    }
    record(t, action, labels) {
        for (const label of labels)
            t.events.push({ label, action, actor: this.b.actingAs, at: this.b.now() });
    }
    touch(t) {
        t.updatedAt = this.b.now();
    }
    rel(t) {
        return this.b.opts.native ? t.rel : parseRelations(t.body).relations;
    }
    setRel(t, r) {
        if (this.b.opts.native)
            t.rel = r;
        else
            t.body = renderRelations(t.body, r);
        this.touch(t);
    }
    summary(t) {
        return {
            id: String(t.number),
            number: t.number,
            url: `https://fake/${this.repo}/issues/${t.number}`,
            title: t.title,
            state: t.state,
            labels: [...t.labels],
            assignee: t.assignees[0] ?? null,
            assignees: [...t.assignees],
            updatedAt: t.updatedAt,
            createdAt: t.createdAt,
            ...(t.closedAt && { closedAt: t.closedAt }),
            author: t.author,
            authorTrusted: this.b.isTrusted(t.author),
            authorIsBot: this.b.isBot(t.author),
        };
    }
    full(t) {
        const r = this.rel(t);
        const closeReason = t.state === 'closed' ? (t.closeReason ?? 'completed') : null;
        const body = parseRelations(t.body).body;
        return {
            ...this.summary(t),
            body,
            parent: r.parent,
            blockedBy: [...r.blockedBy],
            links: [...r.links],
            closeReason,
        };
    }
    async list(opts = {}) {
        const { state = 'open', labels = [] } = opts;
        return this.visible()
            .filter((t) => (state === 'all' || t.state === state) && labels.every((l) => t.labels.includes(l)))
            .map((t) => ({ ...this.summary(t), body: t.body }));
    }
    async get(id) {
        return this.full(this.t(id));
    }
    async poll(cursor) {
        const changes = this.visible()
            .filter((t) => cursor === null || t.updatedAt >= cursor)
            .sort((a, b) => a.updatedAt.localeCompare(b.updatedAt))
            .map((t) => this.summary(t));
        return { changes, next: changes.at(-1)?.updatedAt ?? cursor };
    }
    async create(n) {
        const number = this.b.nextNumber(this.repo);
        const t = {
            number,
            title: n.title,
            body: n.body ?? '',
            state: 'open',
            labels: [...(n.labels ?? [])],
            assignees: [],
            author: n.author ?? this.b.opts.user ?? 'fake',
            createdAt: '',
            updatedAt: '',
            closeReason: null,
            rel: { parent: null, blockedBy: [], links: [] },
            comments: [],
            events: [],
        };
        this.record(t, 'labeled', t.labels);
        this.touch(t);
        t.createdAt = t.updatedAt;
        this.items.set(number, t);
        return this.full(t);
    }
    async comment(id, body) {
        const t = this.t(id);
        const commentId = `${t.number}-${t.comments.length + 1}`;
        const c = { id: commentId, author: this.b.actingAs, body, createdAt: '', updatedAt: '' };
        t.comments.push(c);
        this.touch(t);
        c.createdAt = c.updatedAt = t.updatedAt;
        return c;
    }
    async update(id, patch) {
        const t = this.t(id);
        if (patch.title !== undefined)
            t.title = patch.title;
        if (patch.body !== undefined)
            t.body = this.b.opts.native ? patch.body : renderRelations(patch.body, parseRelations(t.body).relations);
        this.touch(t);
    }
    async updateComment(id, commentId, body) {
        const t = this.t(id);
        const c = t.comments.find((x) => x.id === commentId);
        if (!c)
            throw new Error(`no comment ${commentId}`);
        c.body = body;
        this.touch(t);
        c.updatedAt = t.updatedAt;
        return c;
    }
    async listComments(id, since) {
        return this.t(id).comments.filter((c) => !since || c.updatedAt >= since);
    }
    async addLabels(id, labels) {
        this.b.maybeFail('addLabels');
        const t = this.t(id);
        const added = labels.filter((l) => !t.labels.includes(l));
        t.labels.push(...added);
        this.record(t, 'labeled', added);
        this.touch(t);
    }
    async removeLabels(id, labels) {
        this.b.maybeFail('removeLabels');
        const t = this.t(id);
        this.record(t, 'unlabeled', t.labels.filter((l) => labels.includes(l)));
        t.labels = t.labels.filter((l) => !labels.includes(l));
        this.touch(t);
    }
    async labelEvents(id) {
        return [...this.t(id).events];
    }
    async whoami() {
        return this.b.login;
    }
    async claim(id, assignee) {
        const t = this.t(id);
        if (!(this.b.opts.users ?? [this.b.opts.user ?? 'fake']).includes(assignee))
            throw Object.assign(new Error(`claim failed: ${assignee} unknown`), { status: 422 });
        if (!t.assignees.includes(assignee))
            t.assignees.push(assignee);
        this.touch(t);
    }
    async release(id) {
        const t = this.t(id);
        t.assignees = [];
        this.touch(t);
    }
    async userExists(login) {
        return (this.b.opts.users ?? [this.b.opts.user ?? 'fake']).includes(login);
    }
    async unassign(id, assignees) {
        const t = this.t(id);
        t.assignees = t.assignees.filter((a) => !assignees.includes(a));
        this.touch(t);
    }
    async close(id, reason) {
        const t = this.t(id);
        t.state = 'closed';
        t.closeReason = reason;
        if (!this.b.opts.native)
            t.labels.push(closeReasonLabel(reason));
        this.touch(t);
        t.closedAt = t.updatedAt;
    }
    async reopen(id) {
        const t = this.t(id);
        t.labels = t.labels.filter((l) => l !== closeReasonLabel(t.closeReason ?? 'completed'));
        t.state = 'open';
        t.closeReason = null;
        delete t.closedAt;
        this.touch(t);
    }
    async addSubTicket(parentId, childId) {
        this.t(parentId);
        const c = this.t(childId);
        const r = this.rel(c);
        if (r.parent)
            throw new Error('Sub issue may only have one parent');
        this.setRel(c, { ...r, parent: parentId });
    }
    async listSubTickets(parentId) {
        return [...this.items.values()].filter((t) => this.rel(t).parent === parentId).map((t) => this.summary(t));
    }
    async addBlockedBy(id, blockerId) {
        const t = this.t(id);
        this.t(blockerId);
        const r = this.rel(t);
        if (r.blockedBy.includes(blockerId))
            throw new Error('already blocked');
        this.setRel(t, { ...r, blockedBy: [...r.blockedBy, blockerId] });
    }
    async removeSubTicket(parentId, childId) {
        const c = this.t(childId);
        const r = this.rel(c);
        if (r.parent === parentId)
            this.setRel(c, { ...r, parent: null });
    }
    async removeBlockedBy(id, blockerId) {
        const t = this.t(id);
        const r = this.rel(t);
        if (!r.blockedBy.includes(blockerId))
            return;
        this.setRel(t, { ...r, blockedBy: r.blockedBy.filter((b) => b !== blockerId) });
    }
    async addLink(id, url) {
        const t = this.t(id);
        const r = this.rel(t);
        this.setRel(t, { ...r, links: [...r.links, url] });
    }
    async frontier(parentId) {
        return (await this.listSubTickets(parentId)).filter((s) => s.state === 'open' && this.rel(this.t(s.id)).blockedBy.every((b) => this.t(b).state === 'closed'));
    }
}

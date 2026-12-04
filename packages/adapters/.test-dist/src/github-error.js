export class GithubError extends Error {
    status;
    constructor(status, method, path, detail) {
        super(`GitHub ${method} ${path} -> ${status}: ${detail.slice(0, 300)}`);
        this.status = status;
    }
}

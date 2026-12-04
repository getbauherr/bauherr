import { GitlabHttp } from './gitlab.js';
export class GitlabApi extends GitlabHttp {
    json(method, path, body, opts) {
        return super.json(method, path, body, opts);
    }
    paginate(path) {
        return super.paginate(path);
    }
}

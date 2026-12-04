import { Http } from './github.js';
export class GithubApi extends Http {
    json(method, path, body, opts) {
        return super.json(method, path, body, opts);
    }
    paginate(path, pick) {
        return super.paginate(path, pick);
    }
}

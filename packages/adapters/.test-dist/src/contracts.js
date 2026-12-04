/** Thrown by `putFile` when `expectSha` no longer matches the file. */
export class Conflict extends Error {
}
/**
 * Label of the link button to a PR of the forge `kind` ("github" or "gitlab"), in plain words; "Open merge request" for
 * an unknown kind. Pure: needs no Connection secret.
 */
export const linkLabel = (kind, number) => kind === 'github'
    ? `Open pull request #${number} on GitHub`
    : kind === 'gitlab'
        ? `Open merge request !${number} on GitLab`
        : 'Open merge request';
/** The forge refused to enqueue the PR (not mergeable, no queue on the branch); the message is the forge's. */
export class NotQueueableError extends Error {
}
/** The forge accepted the merge but has not finished it; retry later without counting a failure. */
export class MergePendingError extends Error {
}

import { createHash } from 'node:crypto';
export const blobSha = (c) => createHash('sha1').update(c).digest('hex');

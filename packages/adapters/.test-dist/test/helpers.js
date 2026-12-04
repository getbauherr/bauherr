export const json = (body, init = {}) => new Response(JSON.stringify(body), { status: 200, ...init });
export const urlOf = (input) => typeof input === 'string' ? input : input instanceof URL ? input.href : input.url;
export const bodyOf = (init) => typeof init?.body === 'string' ? JSON.parse(init.body) : undefined;

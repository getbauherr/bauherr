export const fetchStub = (stub: (...args: Parameters<typeof fetch>) => Promise<Response>): typeof fetch =>
  Object.assign(stub, { preconnect: () => {} })

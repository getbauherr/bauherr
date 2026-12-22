export const SESSION_ROLES = ['builder', 'verifier', 'reviewer']

export const connectPrompt = (role: string): string => `Connect to bauherr as ${role} and work the queue.`

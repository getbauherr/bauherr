export type ImageRef = { id: number; caption: string; html?: boolean }

export const sourceOf = (image: ImageRef): string => `/api/attachments/${image.id}`

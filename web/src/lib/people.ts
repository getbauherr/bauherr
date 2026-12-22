export const ROLES = ['admin', 'bauherr', 'product-owner'] as const

export type Role = (typeof ROLES)[number]

export const assignmentWords = (
  rows: { workspace: string; scope: 'workspace' | 'products'; products: string[] }[],
): string =>
  rows.length
    ? rows
        .map((r) =>
          r.scope === 'workspace'
            ? `All Products of ${r.workspace}`
            : r.products.join(', ') || `No Products in ${r.workspace}`,
        )
        .join('; ')
    : 'Nothing assigned'

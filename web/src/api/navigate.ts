type Wiring = {
  navigate: (to: string, options?: { replace?: boolean }) => Promise<void>
  revalidate: () => Promise<void>
}

let wiring: Wiring = {
  navigate: async (to) => window.location.assign(to),
  revalidate: async () => {},
}

export const connectRouter = (next: Wiring): void => {
  wiring = next
}

export const navigateTo = (to: string, options?: { replace?: boolean }): Promise<void> => wiring.navigate(to, options)

export const revalidate = (): Promise<void> => wiring.revalidate()

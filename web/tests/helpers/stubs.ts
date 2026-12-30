const globalBackup = new Map<string, unknown>()

export const stubGlobal = (key: string, value: unknown) => {
  if (!globalBackup.has(key)) globalBackup.set(key, Reflect.get(globalThis, key))
  Reflect.set(globalThis, key, value)
}

export const unstubAllGlobals = () => {
  for (const [key, value] of globalBackup) Reflect.set(globalThis, key, value)
  globalBackup.clear()
}

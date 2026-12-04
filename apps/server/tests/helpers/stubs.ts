const envBackup = new Map<string, string | undefined>()
const globalBackup = new Map<string, unknown>()

export const stubEnv = (key: string, value: string) => {
  if (!envBackup.has(key)) envBackup.set(key, process.env[key])
  process.env[key] = value
}

export const unstubAllEnvs = () => {
  for (const [key, value] of envBackup) {
    if (value === undefined) delete process.env[key]
    else process.env[key] = value
  }
  envBackup.clear()
}

export const stubGlobal = (key: string, value: unknown) => {
  if (!globalBackup.has(key)) globalBackup.set(key, Reflect.get(globalThis, key))
  Reflect.set(globalThis, key, value)
}

export const unstubAllGlobals = () => {
  for (const [key, value] of globalBackup) Reflect.set(globalThis, key, value)
  globalBackup.clear()
}

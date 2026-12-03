export type ChatTurn = { role: 'user' | 'assistant'; content: string }
export class ModelUnavailable extends Error {
  constructor(message: string) {
    super(message)
    this.name = new.target.name
  }
}

export class ModelNotConnected extends ModelUnavailable {}

export type RetroModel = (workspace: number, system: string, turns: ChatTurn[]) => Promise<string>
